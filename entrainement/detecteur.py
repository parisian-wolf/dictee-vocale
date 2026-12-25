"""Référence Python du détecteur (entraînement et mesures). Le .exe le refait en Rust : compagnon/."""
import json
import os

import numpy as np
import onnxruntime as ort

# Frontal log-mel, partagé avec l'entraînement.
FREQ, TRAME, PAS, NFFT, NMEL = 16000, 400, 160, 512, 40
CLASSES = ("autre", "envoyer", "ta_gueule")


def _banc():
    mel = np.linspace(2595 * np.log10(1 + 60 / 700), 2595 * np.log10(1 + 7600 / 700), NMEL + 2)
    hz = 700 * (10 ** (mel / 2595) - 1)
    f = np.fft.rfftfreq(NFFT, 1 / FREQ)
    g, c, d = hz[:-2, None], hz[1:-1, None], hz[2:, None]
    return np.maximum(0, np.minimum((f - g) / (c - g), (d - f) / (d - c))).astype(np.float32)


BANC, FENETRE = _banc(), np.hanning(TRAME).astype(np.float32)
SILENCE = float(np.log(1e-5))


def logmel(x):
    """x : float32 dans [-1, 1], au moins TRAME échantillons -> (NMEL, trames)."""
    t = np.lib.stride_tricks.sliding_window_view(x, TRAME)[::PAS] * FENETRE
    p = np.abs(np.fft.rfft(t, NFFT)).astype(np.float32) ** 2
    return np.log(BANC @ p.T + 1e-5)


class Detecteur:
    def __init__(self, dossier: str | None = None):
        ici = os.path.dirname(os.path.abspath(__file__))
        # Par défaut : le réseau ONNX est ici, les réglages sont ceux embarqués dans le .exe.
        reglages = dossier or os.path.join(ici, "..", "compagnon", "modele")
        dossier = dossier or ici
        with open(os.path.join(reglages, "modele.json"), encoding="utf-8") as f:
            self.cfg = json.load(f)
        o = ort.SessionOptions()
        o.intra_op_num_threads = o.inter_op_num_threads = 1
        self.net = ort.InferenceSession(os.path.join(dossier, "modele.onnx"), o,
                                        providers=["CPUExecutionProvider"])
        self.ecouter(None)

    def ecouter(self, commande: str | None) -> None:
        """Choisit la commande attendue (None : sourd) et remet tout à zéro."""
        if commande not in (None, *CLASSES[1:]):
            raise ValueError(commande)
        self.commande = commande
        self._reste = np.zeros(0, np.float32)
        self._mel = np.full((NMEL, self.cfg["trames"]), SILENCE, np.float32)
        self._t = 0  # en trames de 10 ms
        self._vu, self._arme, self._crete, self._fond = [], True, 0.0, 0.0

    def pousser(self, pcm) -> str | None:
        """pcm : int16 mono 16 kHz, longueur libre."""
        if self.commande is None:
            return None
        x = np.concatenate([self._reste, np.asarray(pcm, np.float32) / 32768])
        if len(x) < TRAME:
            self._reste = x
            return None
        m = logmel(x)
        self._reste = x[m.shape[1] * PAS:]
        resultat, saut = None, self.cfg["saut"]
        i = 0
        while i < m.shape[1]:
            n = min(saut - self._t % saut, m.shape[1] - i)
            self._mel = np.concatenate([self._mel[:, n:], m[:, i:i + n]], axis=1)
            self._t += n
            i += n
            if self._t % saut == 0 and self._decoder(self._proba()):
                resultat = self.commande
        return resultat

    def _proba(self):
        p = self.net.run(None, {"mel": self._mel[None]})[0]
        return float(p[0, CLASSES.index(self.commande)])

    def _decoder(self, p):
        """Compte les pics séparés par un creux ; vrai au troisième d'affilée."""
        c = self.cfg["commandes"][self.commande]
        t, vu = self._t, self._vu
        if not self._arme:  # dans un pic : on attend que la probabilité retombe nettement
            self._crete = max(self._crete, p)
            if p > c["creux"] * self._crete:
                return False
            self._arme, self._fond = True, p
        self._fond = min(self._fond, p)
        if p < c["seuil"] or p * c["creux"] < self._fond:
            return False
        if vu and t - vu[-1] < self.cfg["refractaire"]:
            return False
        self._arme, self._crete = False, p
        if vu and t - vu[-1] > self.cfg["ecart_max"]:
            vu.clear()
        vu.append(t)
        del vu[:-3]
        if len(vu) == 3 and vu[2] - vu[0] <= self.cfg["total_max"]:
            vu.clear()
            return True
        return False
