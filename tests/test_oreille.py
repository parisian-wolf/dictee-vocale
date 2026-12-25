import contextlib
import io
import json
import os
import sys
import time
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "mod", "oreille"))
import oreille  # noqa: E402
from boutons import Boutons  # noqa: E402


class FauxBoutons:
    encore = 1

    def lire_brouillon(self):
        return "été envoyer"

    def ouvrir_dictee(self):
        raise RuntimeError("pas de bouton")

    def lire_reponse(self):
        pass

    def lecture_en_cours(self):
        self.encore -= 1
        return self.encore >= 0


class FauxDetecteur:
    commande = None

    def ecouter(self, commande):
        self.commande = commande

    def pousser(self, son):
        return self.commande


class Protocole(unittest.TestCase):
    def test_protocole(self):
        recevoir = []

        def entree():
            yield 'pas du json\n'
            for i, faire in enumerate(("etat", "lire_brouillon", "ouvrir_dictee", "lire_reponse")):
                yield json.dumps({"id": i, "faire": faire}) + "\n"
            yield '{"ecouter": "envoyer"}\n'
            recevoir[0](b"son")
            time.sleep(2.5)

        @contextlib.contextmanager
        def micro(rappel):
            recevoir.append(rappel)
            yield

        sortie = io.StringIO()
        oreille.servir(entree(), sortie, FauxBoutons, FauxDetecteur(), micro)
        lignes = [json.loads(x) for x in sortie.getvalue().splitlines()]
        reponses = {x["id"]: x for x in lignes if "id" in x}
        self.assertTrue(reponses[0]["ok"])
        self.assertEqual(reponses[1]["texte"], "été envoyer")
        self.assertEqual(reponses[2], {"id": 2, "ok": False, "erreur": "pas de bouton"})
        self.assertIn({"commande": "envoyer"}, lignes)
        self.assertIn({"evenement": "lecture_finie"}, lignes)


class Nom:
    def __init__(self, nom):
        self.Name = nom


class Motifs(unittest.TestCase):
    def test_noms(self):
        with open(os.path.join(oreille.ICI, "config.json"), encoding="utf-8") as f:
            b = Boutons(json.load(f), auto=object())
        liste = [Nom(n) for n in ("Allow", "Stop", "Read aloud", "Dictate", "Read aloud")]
        b.controles = lambda type_: liste
        lire, couper, dicter = b.chercher("lire", "arreter_lecture", "ouvrir_dictee")
        self.assertIs(lire, liste[-1])
        self.assertIsNone(couper)
        self.assertIs(dicter, liste[3])


if __name__ == "__main__":
    unittest.main()
