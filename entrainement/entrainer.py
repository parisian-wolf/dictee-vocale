"""Fabrique les fenêtres, entraîne le petit réseau, mine les fausses alertes, exporte l'ONNX.

python entrainer.py --travail DOSSIER [--ma-voix ma_voix]
"""
import argparse, glob, json, os, pickle, random, time, wave
from multiprocessing import Pool

import numpy as np
import torch
from torch import nn
from scipy.signal import resample_poly

from donnees import F, bruit, reverberer, rms, rogner, segments, telephone
from detecteur import CLASSES, NMEL, PAS, TRAME, logmel

TRAMES, SAUT = 120, 8
L = TRAME + (TRAMES - 1) * PAS
ICI = os.path.dirname(os.path.abspath(__file__))
MODELE = os.path.join(ICI, "..", "compagnon", "modele")  # embarqué dans le .exe
ONNX = os.path.join(ICI, "modele.onnx")


def ecrire_poids(onnx_path=ONNX, bin_path=os.path.join(MODELE, "modele.bin")):
    """Poids pour le .exe : float32 petit-boutiste, dans l'ordre d'emploi par les nœuds."""
    import onnx
    from onnx import numpy_helper
    g = onnx.load(onnx_path).graph
    poids = {i.name: numpy_helper.to_array(i) for i in g.initializer}
    with open(bin_path, "wb") as f:
        for n in g.node:
            for nom in n.input:
                if nom in poids:
                    f.write(poids[nom].astype("<f4").tobytes())


def lire_wav(p):
    with wave.open(p) as w:
        assert w.getframerate() == F and w.getnchannels() == 1
        return np.frombuffer(w.readframes(w.getnframes()), np.int16)


def ma_voix(dossier, s, reel):
    """Triples enregistrés par mains-libres.exe --enregistrer : ajoutés en positifs, ~1 positif sur 4."""
    for mot in CLASSES[1:]:
        pris, fichiers = [], glob.glob(f"{dossier}/{mot}_*.wav")
        for p in fichiers:
            m = segments(lire_wav(p), 0.08)
            if len(m) == 3:
                pris += m
        print(f"ma voix, {mot} : {len(pris) // 3}/{len(fichiers)} prises découpées en trois")
        if pris:
            s[mot] += pris * max(1, len(s[mot]) // (4 * len(pris)))
    libre = [lire_wav(p) for p in glob.glob(f"{dossier}/libre*.wav")]
    reel += libre * 20


def _init(s, reel):
    global S, REEL
    S, REEL = s, reel


def morceau(rng, n):
    """n échantillons de parole quelconque, de silence ou de mot proche."""
    r = rng.random()
    if r < 0.3:
        return np.zeros(n, np.float32)
    x = rng.choice(REEL if r < 0.7 else S["phrases"] if r < 0.85 else S["proches"])
    if len(x) < n:
        x = np.pad(x, (n - len(x), 0) if rng.random() < 0.5 else (0, n - len(x)))
    d = rng.randrange(len(x) - n + 1)
    return x[d:d + n].astype(np.float32) / 32768


def vitesse(x, rng):
    x = x.astype(np.float32) / 32768
    q = rng.randint(86, 118)
    return resample_poly(x, q, 100).astype(np.float32) if q != 100 and len(x) else x


def poser(fond, mot, fin):
    """Écrit `mot` dans `fond` pour qu'il finisse à l'indice `fin`."""
    a, b = max(0, fin - len(mot)), min(len(fond), fin)
    if b > a:
        fond[a:b] = mot[a - (fin - len(mot)):len(mot) - (fin - b)]
    return fin - len(mot)


def fenetre(rng):
    nr = np.random.default_rng(rng.getrandbits(32))
    r, classe = rng.random(), 0
    x = np.zeros(L, np.float32)
    mot = rng.choice((1, 2))
    if r < 0.75:  # un mot placé quelque part
        if r < 0.34:  # vient de finir : positif
            classe = mot
            fin = L - rng.randrange(int(0.24 * F))
            w = vitesse(rng.choice(S[CLASSES[mot]]), rng)
        elif r < 0.46:  # fini depuis un moment
            fin = L - rng.randrange(int(0.45 * F), int(1.1 * F))
            w = vitesse(rng.choice(S[CLASSES[mot]]), rng)
        elif r < 0.53:  # à peine commencé
            w = vitesse(rng.choice(S[CLASSES[mot]]), rng)
            fin = L + int(len(w) * rng.uniform(0.45, 0.8))
        else:  # mot proche
            fin = L - rng.randrange(int(0.3 * F))
            w = vitesse(rng.choice(S["proches"]), rng)
        debut = fin - len(w)
        if debut > 800 and rng.random() < 0.75:  # ce qui précède : souvent le même mot
            avant = debut + rng.randrange(-int(0.4 * F), int(0.04 * F))
            if avant > 0:
                if rng.random() < 0.5:
                    poser(x[:avant], vitesse(rng.choice(S[CLASSES[mot]]), rng), avant)
                else:
                    x[:avant] = morceau(rng, avant)
        poser(x, w, fin)
        if L - fin > 1600 and rng.random() < 0.5:
            d = fin + rng.randrange(400, int(0.25 * F))
            if d < L:
                x[d:] = morceau(rng, L - d)
    else:
        x = morceau(rng, L)
    niveau = rms(x[np.abs(x) > 0.005]) if (np.abs(x) > 0.005).any() else 0.05
    if rng.random() < 0.3:
        x = reverberer(x, nr)
    if rng.random() < 0.75:
        b = bruit(L, nr) if rng.random() < 0.8 else rng.choice(REEL)[:L].astype(np.float32)
        b = np.resize(b, L)
        x = x + b * (niveau / rms(b) * 10 ** (-rng.uniform(3, 35) / 20))
    x = x * 10 ** (rng.uniform(-30, 6) / 20)
    if rng.random() < 0.35:
        x = telephone(x)
    return logmel(np.clip(x, -1, 1).astype(np.float32)), classe


def _lot(tache):
    graine, n = tache
    rng = random.Random(graine)
    X, y = zip(*(fenetre(rng) for _ in range(n)))
    return np.stack(X).astype(np.float16), np.array(y, np.int64)


class Bloc(nn.Sequential):
    def __init__(self, c, pas):
        super().__init__(nn.Conv1d(c, c, 9, pas, 4, groups=c, bias=False), nn.Conv1d(c, c, 1, bias=False),
                         nn.BatchNorm1d(c), nn.ReLU())


class Reseau(nn.Module):
    def __init__(self, c=112):
        super().__init__()
        self.corps = nn.Sequential(
            nn.Conv1d(NMEL, c, 5, 2, 2, bias=False), nn.BatchNorm1d(c), nn.ReLU(),
            Bloc(c, 1), Bloc(c, 2), Bloc(c, 1), Bloc(c, 2), Bloc(c, 1),
            nn.Conv1d(c, 32, 1), nn.ReLU())
        self.tete = nn.Sequential(nn.Flatten(), nn.Dropout(0.2), nn.Linear(32 * TRAMES // 8, 3))

    def forward(self, x):
        x = (x - x.mean((1, 2), keepdim=True)) / 4
        return self.tete(self.corps(x))


def deformer(x):
    """Étire ou tasse l'axe des fréquences : imite d'autres conduits vocaux."""
    f = (torch.arange(NMEL) * random.uniform(0.88, 1.12) + random.uniform(-1, 1)).clamp(0, NMEL - 1)
    a = f.long().clamp(max=NMEL - 2)
    p = (f - a)[None, :, None]
    return x[:, a] * (1 - p) + x[:, a + 1] * p


def apprendre(net, X, y, epoques, lr):
    opt = torch.optim.AdamW(net.parameters(), lr, weight_decay=0.02)
    lots = len(X) // 256
    sch = torch.optim.lr_scheduler.OneCycleLR(opt, lr, total_steps=epoques * lots, pct_start=0.15)
    for e in range(epoques):
        t0, somme, ordre = time.time(), 0, torch.randperm(len(X))
        net.train()
        for i in range(lots):
            k = ordre[i * 256:(i + 1) * 256]
            x = X[k].float()
            f, t = random.randrange(NMEL - 6), random.randrange(TRAMES - 10)
            x[::2, f:f + random.randrange(6)] = x.mean()
            x[1::2, :, t:t + random.randrange(10)] = x.mean()
            x = torch.cat([deformer(m) for m in x.split(32)])
            perte = nn.functional.cross_entropy(net(x), y[k])
            opt.zero_grad()
            perte.backward()
            opt.step()
            sch.step()
            somme += perte.item()
        print(f"époque {e + 1}/{epoques} perte {somme / lots:.4f} ({time.time() - t0:.0f} s)", flush=True)


@torch.no_grad()
def miner(net, sons, rng, seuil=0.15):
    """Fenêtres de parole sans mot-clé où le réseau croit en entendre un."""
    net.eval()
    durs = []
    for i, x in enumerate(sons):
        x = x.astype(np.float32) / 32768
        if i % 2:
            x = telephone(x)
        if len(x) < L:
            x = np.pad(x, (L - len(x), 0))
        m = torch.from_numpy(logmel(x))
        w = m.unfold(1, TRAMES, SAUT).permute(1, 0, 2)
        p = net(w).softmax(1)[:, 1:].amax(1)
        durs += [w[j].half().clone() for j in torch.nonzero(p > seuil).flatten()]
    return torch.stack(durs) if durs else torch.zeros(0, NMEL, TRAMES).half()


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--travail", default="travail")
    a.add_argument("--ma-voix")
    a.add_argument("--fenetres", type=int, default=400_000)
    a.add_argument("--epoques", type=int, default=10)
    o = a.parse_args()
    torch.manual_seed(0)
    torch.set_num_threads(4)
    s = pickle.load(open(f"{o.travail}/synth.pkl", "rb"))
    reel = pickle.load(open(f"{o.travail}/reel.pkl", "rb"))["train"]  # val et test : jamais vus
    if o.ma_voix:
        ma_voix(o.ma_voix, s, reel)
    s = {k: [x for x in v if len(x) > 1600] for k, v in s.items()}
    print({k: len(v) for k, v in s.items()})
    X = torch.empty(o.fenetres, NMEL, TRAMES, dtype=torch.float16)
    y = torch.empty(o.fenetres, dtype=torch.long)
    t0, i = time.time(), 0
    with Pool(4, _init, (s, reel)) as p:
        for bx, by in p.imap(_lot, [(g, 2000) for g in range(o.fenetres // 2000)]):
            X[i:i + len(by)], y[i:i + len(by)] = torch.from_numpy(bx), torch.from_numpy(by)
            i += len(by)
    print(f"{i} fenêtres en {time.time() - t0:.0f} s", flush=True)
    net = Reseau()
    print("paramètres :", sum(p.numel() for p in net.parameters()), flush=True)
    apprendre(net, X, y, o.epoques, 4e-3)
    torch.save(net.state_dict(), f"{o.travail}/reseau.pt")

    durs = miner(net, reel + s["proches"] + s["phrases"], random.Random(1))
    print("fenêtres difficiles minées :", len(durs), flush=True)
    if len(durs):
        r = durs.repeat(max(1, min(8, 40_000 // len(durs))), 1, 1)
        k = torch.randperm(len(X))[:150_000]
        apprendre(net, torch.cat([X[k], r]), torch.cat([y[k], torch.zeros(len(r), dtype=torch.long)]), 4, 1e-3)
        torch.save(net.state_dict(), f"{o.travail}/reseau.pt")

    class Export(nn.Module):
        def __init__(self, n):
            super().__init__()
            self.n = n

        def forward(self, x):
            return self.n(x).softmax(1)

    torch.onnx.export(Export(net.eval()), torch.zeros(1, NMEL, TRAMES), ONNX,
                      input_names=["mel"], output_names=["p"], opset_version=17, dynamo=False)
    cfg = {"trames": TRAMES, "saut": SAUT, "refractaire": 30, "ecart_max": 220, "total_max": 420,
           "commandes": {c: {"seuil": 0.1, "creux": 0.85} for c in CLASSES[1:]}}
    json.dump(cfg, open(f"{MODELE}/modele.json", "w"), indent=1)
    ecrire_poids()
    print("modèle :", os.path.getsize(ONNX), "octets ; recompiler compagnon/ pour l'embarquer")


if __name__ == "__main__":
    main()
