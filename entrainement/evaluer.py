"""Règle les seuils sur la validation, puis mesure sur le test, via Detecteur.pousser.

python evaluer.py --travail DOSSIER
"""
import argparse, itertools, json, pickle
from multiprocessing import Pool

import numpy as np

from donnees import F, bruit, rms, telephone
from entrainer import MODELE
from detecteur import CLASSES, Detecteur

CONDITIONS = ("propre", "bruit 10 dB", "téléphone", "téléphone + bruit 15 dB")


def condition(x, c, graine):
    rng = np.random.default_rng(graine)
    y = np.pad(x.astype(np.float32) / 32768, F)
    if "bruit" in c:
        b = bruit(len(y), rng)
        y = y + b * (rms(x.astype(np.float32) / 32768) / rms(b) * 10 ** (-int(c.split()[-2]) / 20))
    if "téléphone" in c:
        y = telephone(y)
    return (np.clip(y, -1, 1) * 32767).astype(np.int16)


class Trace(Detecteur):
    """Même flux, mais garde les probabilités pour rejouer le décodage."""
    def _decoder(self, p):
        self.trace.append((self._t, p))
        return False


def flux(d, commande, x):
    """Nombre de déclenchements, par le vrai pousser() en blocs de 80 ms."""
    d.ecouter(commande)
    return sum(d.pousser(x[i:i + 1280]) is not None for i in range(0, len(x), 1280))


def tracer(tache):
    commande, x = tache
    d = Trace()
    d.trace = []
    flux(d, commande, x)
    return d.trace


def rejouer(d, commande, trace):
    d.ecouter(commande)
    n = 0
    for d._t, p in trace:
        n += d._decoder(p)
    return n


def compter(tache):
    commande, x = tache
    return flux(Detecteur(), commande, x)


def compter_reel(tache):
    commande, x, tel = tache
    if tel:
        x = (np.clip(telephone(x.astype(np.float32) / 32768), -1, 1) * 32767).astype(np.int16)
    return flux(Detecteur(), commande, x)


def jeux(e, mot):
    """Positifs par condition, et sons qui ne doivent jamais déclencher `mot`."""
    pos = {c: [condition(x, c, i) for i, (m, x) in enumerate(e["triples"]) if m == mot] for c in CONDITIONS}
    neg = {
        "un ou deux": [condition(x, CONDITIONS[i % 4], i) for i, (m, x) in enumerate(e["simples"]) if m == mot],
        "jurons": [condition(x, CONDITIONS[i % 4], i) for i, x in enumerate(e["jurons"])],
        "mots proches x3": [condition(x, CONDITIONS[i % 4], i) for i, x in enumerate(e["proches"])],
    }
    return pos, neg


def regler(pool, essais, reel, cfg):
    d = Detecteur()
    for mot in CLASSES[1:]:
        pos, neg = jeux(essais, mot)
        sons = [x for v in pos.values() for x in v]
        faux = [x for v in neg.values() for x in v]
        long = np.concatenate(reel)
        heure = [long[i:i + 600 * F] for i in range(0, len(long), 600 * F)]
        t = pool.map(tracer, [(mot, x) for x in sons + faux + heure], 1)
        meilleur = None
        for s, creux in itertools.product((0.03, 0.05, 0.1, 0.15, 0.2, 0.3, 0.4, 0.55, 0.7, 0.85), (0.5, 0.7, 0.85)):
            d.cfg = {**cfg, "commandes": {mot: {"seuil": s, "creux": creux}}}
            n = [rejouer(d, mot, x) for x in t]
            det = np.mean([k > 0 for k in n[:len(sons)]])
            fp = np.mean([k > 0 for k in n[len(sons):len(sons) + len(faux)]])
            far = sum(n[len(sons) + len(faux):])
            note = (round(float(det - 2 * fp - 0.05 * far), 4), s, creux)
            if meilleur is None or note > meilleur[0]:
                meilleur = (note, {"seuil": s, "creux": creux}, det, fp, far)
        _, cfg["commandes"][mot], det, fp, far = meilleur
        print(f"réglage {mot} : {cfg['commandes'][mot]} | validation : "
              f"détection {det:.1%}, faux {fp:.1%}, fausses alertes réelles {far}", flush=True)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--travail", default="travail")
    a.add_argument("--sans-reglage", action="store_true")
    o = a.parse_args()
    essais = pickle.load(open(f"{o.travail}/essais.pkl", "rb"))
    reel = pickle.load(open(f"{o.travail}/reel.pkl", "rb"))
    chemin = f"{MODELE}/modele.json"
    with Pool(4) as pool:
        if not o.sans_reglage:
            cfg = json.load(open(chemin))
            regler(pool, essais["val"], reel["val"], cfg)
            json.dump(cfg, open(chemin, "w"), indent=1)
        blocs = [[]]  # ~10 min chacun, pour ne pas tout charger d'un coup
        for x in reel["test"]:
            blocs[-1].append(x)
            if sum(map(len, blocs[-1])) > 600 * F:
                blocs.append([])
        blocs = [np.concatenate(b) for b in blocs if b]
        heures = sum(map(len, blocs)) / F / 3600
        for mot in CLASSES[1:]:
            print(f"== {mot}")
            for nom in ("test", "upmc"):
                pos, neg = jeux(essais[nom], mot)
                for c, sons in pos.items():
                    n = pool.map(compter, [(mot, x) for x in sons])
                    # les essais alternent : mots synthétisés un à un, puis phrase entière
                    print(f"{nom} détection, {c} : {sum(k > 0 for k in n)}/{len(n)}"
                          f" (mots collés {sum(k > 0 for k in n[::2])}/{len(n[::2])},"
                          f" phrase {sum(k > 0 for k in n[1::2])}/{len(n[1::2])})")
                for c, sons in neg.items():
                    n = pool.map(compter, [(mot, x) for x in sons])
                    print(f"{nom} faux, {c} : {sum(k > 0 for k in n)}/{len(n)}")
            for c, tel in (("large bande", False), ("téléphone", True)):
                n = sum(pool.map(compter_reel, [(mot, x, tel) for x in blocs], 1))
                borne = f", borne à 95 % : {3 / heures:.2f}/h" if n == 0 else ""
                print(f"parole réelle {c} : {n} fausses alertes en {heures:.2f} h = {n / heures:.2f}/h{borne}", flush=True)


if __name__ == "__main__":
    main()
