"""Données : voix de synthèse (mots, phrases, essais) et vraie parole (MLS français).

python donnees.py --travail DOSSIER
"""
import argparse, io, json, os, pickle, random, re, subprocess, sys, urllib.request
from multiprocessing import Pool

import numpy as np
from scipy.signal import fftconvolve, resample_poly

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "mod", "oreille"))
F = 16000
HF = "https://huggingface.co"
KOKORO = f"{HF}/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main"
# Voix Kokoro dont Whisper reconnaît le mot (certaines, avec accent, le disent mal).
BONNES = {
    "envoyer": """af_alloy af_bella af_heart af_kore af_nova af_river am_echo am_eric am_fenrir am_liam am_onyx
        am_puck bf_alice bf_emma bf_lily bm_fable bm_george ef_dora ff_siwis hf_alpha if_sara jf_gongitsune
        jf_nezumi pf_dora zf_xiaoni""".split(),
    "ta_gueule": """af af_alloy af_aoede af_bella af_heart af_jessica af_nova af_river af_sarah am_adam am_echo
        am_fenrir am_liam am_onyx am_puck am_santa bf_emma bf_isabella bm_daniel bm_fable bm_george bm_lewis
        ef_dora em_alex em_santa ff_siwis if_sara jf_gongitsune jf_nezumi pm_alex pm_santa zf_xiaoxiao
        zf_xiaoyi zm_yunyang""".split(),
}
# Voix jamais vues à l'apprentissage (en plus de upmc, tout entière).
VAL = "af_alloy bm_george if_sara am_onyx af_river".split()
TEST = "am_puck bf_emma ef_dora bm_fable am_liam af_nova".split()
MOTS = {
    "envoyer": ["envoyer", "envoyé", "envoyez", "Envoyer !", "envoyer.", "envoyer,", "Envoyez !"],
    "ta_gueule": ["ta gueule", "Ta gueule !", "ta gueule.", "ta gueule,", "Ta gueule…"],
}
PROCHES = ["envoie", "envoi", "envoyons", "renvoyer", "renvoyé", "en voyage", "en voiture", "noyer",
           "employer", "en voyant", "aboyer", "ennuyer", "envoler", "envahir", "essuyer", "tournoyer",
           "avoir", "en vrai", "voyez", "envie", "octroyer", "nettoyer",
           "gueule", "ferme-la", "ta gamelle", "ta guerre", "dégueulasse", "engueuler", "ta mère",
           "t'as gueulé", "ta gueuse", "bégueule", "ta veuve", "ta gorge", "la gueule", "sa gueule",
           "gueuler", "ta guele de bois", "ta goule", "tagada", "ta girouette", "ta puce"]
JURONS = ["putain", "merde", "bordel", "con", "connard", "tu me casses les couilles", "fait chier",
          "nom d'un chien", "oh la vache", "bon sang", "sale con", "mais c'est pas vrai",
          "quelle saloperie", "ça me gonfle", "fais chier ce truc", "nom de Dieu", "espèce d'abruti",
          "il a une sale gueule", "c'est dégueulasse", "ferme ta boîte", "je vais me faire engueuler"]
PHRASES = ["je voudrais que tu regardes le fichier", "on va corriger ce bug tout de suite",
           "ajoute un test pour la fonction", "non, pas comme ça", "attends deux secondes",
           "il faut relire le message avant", "tu peux renvoyer la liste", "on part en voyage demain",
           "je suis en voiture", "envoie-moi le résultat", "est-ce que tu as compris",
           "le serveur ne répond plus", "lance la compilation", "c'est bon, on continue",
           "explique-moi ce que tu as fait", "supprime la dernière ligne"]


def recuperer(url, chemin):
    if not os.path.exists(chemin):
        os.makedirs(os.path.dirname(chemin), exist_ok=True)
        urllib.request.urlretrieve(url, chemin + ".part")
        os.replace(chemin + ".part", chemin)


def rogner(x):
    """Coupe le silence aux deux bouts."""
    if len(x) < 320:
        return x
    e = np.array([np.abs(x[i:i + 160].astype(np.float32)).max() for i in range(0, len(x), 160)])
    ok = np.flatnonzero(e > max(300, 0.04 * e.max()))
    return x[ok[0] * 160:(ok[-1] + 1) * 160] if len(ok) else x[:0]


def segments(x, trou=0.08):
    """Morceaux de parole séparés par au moins `trou` secondes de silence."""
    e = np.array([np.sqrt(np.mean(x[i:i + 160].astype(np.float32) ** 2)) for i in range(0, len(x) - 159, 160)])
    if not len(e):
        return []
    ok = np.flatnonzero(e > max(150, 0.06 * np.percentile(e, 95)))
    if not len(ok):
        return []
    coupes = np.flatnonzero(np.diff(ok) > trou * 100) + 1
    return [x[g[0] * 160:(g[-1] + 1) * 160] for g in np.split(ok, coupes) if len(g) >= 15]


# --- augmentations -----------------------------------------------------------

def bruit(n, rng):
    genre = rng.integers(4)
    b = rng.standard_normal(n).astype(np.float32)
    if genre == 1:  # rose
        s = np.fft.rfft(b)
        b = np.fft.irfft(s / np.sqrt(np.arange(len(s)) + 1), n).astype(np.float32)
    elif genre == 2:  # vent : grave et fluctuant
        b = np.convolve(b, np.ones(80) / 80, "same") * np.interp(np.arange(n), np.linspace(0, n, 8), rng.random(8))
    elif genre == 3:  # pas : coups sourds réguliers
        c = np.zeros(n, np.float32)
        t = np.arange(1600) / F
        coup = np.sin(2 * np.pi * rng.uniform(50, 120) * t) * np.exp(-t * 40) + 0.3 * b[:1600] * np.exp(-t * 80)
        for d in range(int(rng.integers(0, 4000)), n, int(rng.integers(5000, 10000))):
            c[d:d + 1600] += coup[:n - d]
        b = c + 0.02 * b
    return np.asarray(b, np.float32)


def rms(x):
    return float(np.sqrt(np.mean(x ** 2)) + 1e-9)


def reverberer(x, rng):
    rt = rng.uniform(0.1, 0.5)
    t = np.arange(int(rt * F)) / F
    h = rng.standard_normal(len(t)) * np.exp(-6.9 * t / rt) * rng.uniform(0.02, 0.12)
    h[0] = 1
    return fftconvolve(x, h)[:len(x)].astype(np.float32)


def telephone(x, rng=None):
    """Casque DECT/Bluetooth : 8 kHz, quantification loi mu."""
    y = resample_poly(x, 1, 2)
    y = np.sign(y) * np.log1p(255 * np.minimum(np.abs(y), 1)) / np.log(256)
    y = np.round(y * 127) / 127
    y = np.sign(y) * (256 ** np.abs(y) - 1) / 255
    return resample_poly(y, 2, 1)[:len(x)].astype(np.float32)


# --- synthèse ----------------------------------------------------------------

def _init(dossier):
    global VOIES, DOSSIER
    DOSSIER, VOIES = dossier, {}


def _onnx(chemin):
    import onnxruntime as ort
    o = ort.SessionOptions()
    o.intra_op_num_threads = 1  # un fil par processus, sinon ils se marchent dessus
    o.log_severity_level = 3
    return ort.InferenceSession(chemin, o, providers=["CPUExecutionProvider"])


def _piper(voix, loc, texte, rng):
    from piper import PiperVoice, SynthesisConfig
    if voix not in VOIES:
        VOIES[voix] = PiperVoice.load(f"{DOSSIER}/voix/{voix}.onnx")
        VOIES[voix].session = _onnx(f"{DOSSIER}/voix/{voix}.onnx")
    c = SynthesisConfig(speaker_id=None if voix == "siwis" else loc, length_scale=rng.uniform(0.7, 1.4),
                        noise_scale=rng.uniform(0.3, 0.8), noise_w_scale=rng.uniform(0.4, 0.9))
    x = np.concatenate([m.audio_float_array for m in VOIES[voix].synthesize(texte, c)])
    return resample_poly(x, F // 50, VOIES[voix].config.sample_rate // 50)


def _kokoro(voix, texte, rng):
    if "kokoro" not in VOIES:
        from piper.phonemize_espeak import EspeakPhonemizer
        with open(f"{DOSSIER}/ko/tok.json", encoding="utf-8") as f:
            VOIES["kokoro"] = (_onnx(f"{DOSSIER}/ko/m.onnx"), json.load(f)["model"]["vocab"], EspeakPhonemizer())
    net, vocab, phon = VOIES["kokoro"]
    ids = [vocab[c] for p in phon.phonemize("fr", texte) for c in "".join(p) if c in vocab][:500]
    styles = [np.fromfile(f"{DOSSIER}/ko/{v}.bin", np.float32).reshape(-1, 1, 256)[len(ids)] for v in voix.split("+")]
    part = rng.uniform(0.3, 0.7) if len(styles) > 1 else 1
    style = part * styles[0] + (1 - part) * styles[-1]
    x = net.run(None, {"input_ids": np.array([[0, *ids, 0]]), "style": style,
                       "speed": np.array([rng.uniform(0.8, 1.3)], np.float32)})[0][0]
    return resample_poly(x, 2, 3)


def _dire(voix, loc, texte, rng):
    x = _piper(voix, loc, texte, rng) if voix in ("siwis", "upmc") else _kokoro(voix, texte, rng)
    return (np.clip(x, -1, 1) * 32767).astype(np.int16)


def _timbre(x, rng):
    """Autre « locuteur » : hauteur et formants déplacés séparément (WORLD)."""
    import pyworld as pw
    y = x.astype(np.float64) / 32768
    f0, sp, ap = pw.wav2world(y, F)
    k = rng.uniform(0.86, 1.18)
    n = np.arange(sp.shape[1])
    sp = np.stack([np.interp(n / k, n, l) for l in sp])
    y = pw.synthesize(f0 * rng.uniform(0.6, 1.6), np.ascontiguousarray(sp), ap, F)
    return (np.clip(y, -1, 1) * 32767).astype(np.int16)


def _phrase(rng):
    morceaux = [rng.choice(JURONS if rng.random() < 0.6 else PHRASES) for _ in range(rng.randint(1, 3))]
    return rng.choice([", ", " ", " ! "]).join(morceaux) + "."


def _triple(mot, rng):
    m = rng.choice(["envoyer", "envoyé", "envoyez"]) if mot == "envoyer" else "ta gueule"
    s = rng.choice([", ", ". ", " ! ", " ", "… ", ", "])
    return s.join([m] * 3) + rng.choice([".", " !", ""])


PORTEUSES = {
    "envoyer": ["Il faut envoyer, puis voir.", "Bon, envoyer maintenant.", "Je dois envoyer.", "Envoyer envoyer envoyer.",
                "Envoyé, envoyé, envoyé.", "Allez envoyez envoyez."],
    "ta_gueule": ["Bon, ta gueule maintenant.", "Mais ta gueule.", "Ta gueule ta gueule ta gueule.",
                  "Allez, ta gueule, ta gueule !"],
}


def _decoupes(mot, texte, rng):
    """Mot coupé dans une phrase (coarticulation), grâce à l'alignement de Piper."""
    from piper import SynthesisConfig
    c = SynthesisConfig(length_scale=rng.uniform(0.6, 1.3), noise_scale=rng.uniform(0.3, 0.8))
    for m in VOIES["siwis"].synthesize(texte, c, include_alignments=True):
        mots, t, cour = [], 0, None
        for a in m.phoneme_alignments:
            if a.phoneme in " ,.!?…^$;:":
                cour = None
            elif cour:
                cour[0] += a.phoneme
                cour[2] = t + a.num_samples
            else:
                cour = [a.phoneme, t, t + a.num_samples]
                mots.append(cour)
            t += a.num_samples
        if mot == "envoyer":
            bornes = [(a, b) for p, a, b in mots if "vwa" in p]
        else:
            bornes = [(x[1], y[2]) for x, y in zip(mots, mots[1:]) if x[0].startswith("t") and "œl" in y[0]]
        for a, b in bornes:
            y = resample_poly(m.audio_float_array[max(0, a - 300):b + 500], 320, 441)
            yield (np.clip(y, -1, 1) * 32767).astype(np.int16)


def _train(tache):
    voix, graine = tache
    rng = random.Random(graine)
    r = {k: [] for k in ("envoyer", "ta_gueule", "proches", "phrases")}
    k = 30 if voix == "siwis" else 1
    for mot, textes in MOTS.items():
        if voix != "siwis" and not set(voix.split("+")) <= set(BONNES[mot]):
            continue
        sons = [rogner(_dire(voix, 0, rng.choice(textes), rng)) for _ in range(10 * k)]
        for _ in range(3 * k):  # trois d'un coup, redécoupés aux pauses
            s = segments(_dire(voix, 0, _triple(mot, rng), rng), 0.03)
            if len(s) == 3:
                sons += s
        sons = [x for x in sons if 0.25 * F < len(x) < 1.3 * F]
        if voix == "siwis":
            sons += [y for _ in range(60) for t in PORTEUSES[mot] for y in _decoupes(mot, t, rng)
                     if 0.25 * F < len(y) < 1.3 * F]
        r[mot] = sons + [_timbre(x, rng) for x in sons for _ in range(2 if voix == "siwis" else 3)]
    if "+" in voix:  # mélange de voix : positifs seulement
        print("voix", voix, flush=True)
        return r
    r["proches"] = [rogner(_dire(voix, 0, rng.choice(PROCHES), rng)) for _ in range(25 * (30 if voix == "siwis" else 1))]
    r["phrases"] = [rogner(_dire(voix, 0, _phrase(rng), rng)) for _ in range(4 * (40 if voix == "siwis" else 1))]
    print("voix", voix, flush=True)
    return r


def _essais(tache):
    voix, loc, graine = tache
    rng = random.Random(graine)
    r = {"triples": [], "simples": [], "jurons": [], "proches": []}
    for mot in MOTS:
        dire = lambda: rogner(_dire(voix, loc, rng.choice(MOTS[mot]), rng))
        trou = lambda a, b: np.zeros(int(rng.uniform(a, b) * F), np.int16)
        for i in range(8):
            if i % 2:  # phrase entière
                x = _dire(voix, loc, _triple(mot, rng), rng)
            else:  # mots collés, du rythme rapide au lent
                b = (0.05, 0.3) if i % 4 == 0 else (0.3, 1.5)
                x = np.concatenate([dire(), trou(*b), dire(), trou(*b), dire()])
            r["triples"].append((mot, x))
        r["simples"] += [(mot, dire()), (mot, np.concatenate([dire(), trou(0.1, 0.8), dire()])),
                         (mot, np.concatenate([_dire(voix, loc, rng.choice(PHRASES), rng), trou(0, .2), dire()]))]
    r["jurons"] = [_dire(voix, loc, _phrase(rng), rng) for _ in range(14)]
    r["proches"] = [_dire(voix, loc, ", ".join([m] * 3) + ".", rng) for m in rng.sample(PROCHES, 10)]
    print("essais", voix, loc, flush=True)
    return r


def fusion(res):
    return {k: [x for r in res for x in r[k]] for k in res[0]}


def vraie_parole(dossier):
    """Découpe par locuteur : apprentissage ~5 h, réglage ~1,5 h, test le reste."""
    import pyarrow.parquet as pq
    import soundfile as sf
    loc = {}
    for nom in ("1_hours", "9_hours", "dev", "test"):
        p = f"{dossier}/mls/{nom}.parquet"
        recuperer(f"{HF}/datasets/facebook/multilingual_librispeech/resolve/main/french/{nom}-00000-of-00001.parquet", p)
        for lot in pq.ParquetFile(p).iter_batches(64, columns=["audio", "speaker_id", "id", "transcript"]):
            for l in lot.to_pylist():
                x, r = sf.read(io.BytesIO(l["audio"]["bytes"]), dtype="int16")
                assert r == F
                loc.setdefault((nom in ("dev", "test"), l["speaker_id"]), {})[l["id"]] = (x, l["transcript"])
    connus = {s for d, s in loc if not d}
    loc = {s: v for (d, s), v in loc.items() if not (d and s in connus)}
    ordre = sorted(loc)
    random.Random(1).shuffle(ordre)
    res, h = {"train": [], "val": [], "test": []}, {"train": 0, "val": 0, "test": 0}
    for s in ordre:
        d = sum(len(x) for x, _ in loc[s].values()) / F / 3600
        part = "train" if h["train"] < 5 else "val" if h["val"] < 1.5 else "test"
        # à l'apprentissage, on écarte les phrases qui contiennent vraiment les mots
        res[part] += [x for x, t in loc[s].values() if part != "train" or not re.search("envoy[eé]|gueule", t.lower())]
        h[part] += d
    print("vraie parole (h) :", {k: round(v, 2) for k, v in h.items()}, "locuteurs :", len(ordre))
    return res


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--travail", default="travail")
    d = a.parse_args().travail
    for v in ("siwis", "upmc"):
        base = f"{HF}/rhasspy/piper-voices/resolve/main/fr/fr_FR/{v}/medium/fr_FR-{v}-medium.onnx"
        recuperer(base, f"{d}/voix/{v}.onnx")
        recuperer(base + ".json", f"{d}/voix/{v}.onnx.json")
    voix = sorted(set(BONNES["envoyer"]) | set(BONNES["ta_gueule"]))
    recuperer(f"{KOKORO}/onnx/model.onnx", f"{d}/ko/m.onnx")
    recuperer(f"{KOKORO}/tokenizer.json", f"{d}/ko/tok.json")
    for v in voix:
        recuperer(f"{KOKORO}/voices/{v}.bin", f"{d}/ko/{v}.bin")
    # ajoute la sortie des durées (alignement) au modèle siwis
    subprocess.run([sys.executable, "-m", "piper.patch_voice_with_alignment", f"{d}/voix/siwis.onnx"],
                   check=False, capture_output=True)
    rng = random.Random(5)
    melanges = []
    for mot in MOTS:
        libres = [v for v in BONNES[mot] if v not in VAL + TEST]
        melanges += ["+".join(rng.sample(libres, 2)) for _ in range(30)]
    with Pool(4, _init, (d,)) as p:
        t = [("siwis", 1000)] + [(v, i) for i, v in enumerate(voix) if v not in VAL + TEST]
        t += [(m, 500 + i) for i, m in enumerate(melanges)]
        pickle.dump(fusion(p.map(_train, t, 1)), open(f"{d}/synth.pkl", "wb"))
        if not os.path.exists(f"{d}/essais.pkl"):
            essais = {"val": fusion(p.map(_essais, [(v, 0, 2000 + i) for i, v in enumerate(VAL)])),
                      "test": fusion(p.map(_essais, [(v, 0, 3000 + i) for i, v in enumerate(TEST)])),
                      "upmc": fusion(p.map(_essais, [("upmc", i, 4000 + i + 10 * j) for i in (0, 1) for j in range(4)]))}
            pickle.dump(essais, open(f"{d}/essais.pkl", "wb"))
    if not os.path.exists(f"{d}/reel.pkl"):
        pickle.dump(vraie_parole(d), open(f"{d}/reel.pkl", "wb"))


if __name__ == "__main__":
    main()
