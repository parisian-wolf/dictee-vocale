"""Assistant de « mains libres » : micro + détecteur + boutons, en JSON ligne par ligne.

Aucun son n'est enregistré ni envoyé.
"""
import argparse
import contextlib
import json
import os
import queue
import sys
import threading
import time

ICI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, ICI)

FAIRE = ("ouvrir_dictee", "fermer_dictee", "lire_brouillon", "vider_brouillon",
         "lire_reponse", "couper_lecture")
LECTURE_MAX = 600  # secondes


@contextlib.contextmanager
def micro(peripherique, recevoir):
    """Appelle recevoir(int16 mono 16 kHz) ; rééchantillonne si le micro refuse 16 kHz."""
    import numpy as np
    import sounddevice as sd

    def ouvrir(frequence):
        def rappel(data, frames, temps, statut):
            son = data[:, 0].copy()
            if frequence != 16000:
                n = round(len(son) * 16000 / frequence)
                son = np.interp(np.arange(n) * frequence / 16000,
                                np.arange(len(son)), son).astype(np.int16)
            recevoir(son)

        return sd.InputStream(device=peripherique, samplerate=frequence, channels=1,
                              dtype="int16", blocksize=frequence // 10, callback=rappel)

    try:
        flux = ouvrir(16000)
    except sd.PortAudioError:
        flux = ouvrir(int(sd.query_devices(peripherique, "input")["default_samplerate"]))
    with flux:
        yield


def servir(entree, sortie, fabrique_boutons, detecteur, ouvrir_micro):
    """fabrique_boutons est appelée dans le thread qui pilote l'interface."""
    verrou = threading.Lock()
    actions, sons = queue.Queue(), queue.Queue()

    def dire(**message):
        with verrou:
            sortie.write(json.dumps(message, ensure_ascii=False) + "\n")
            sortie.flush()

    def oreille():
        while (element := sons.get()) is not None:
            quoi, valeur = element
            try:
                if quoi == "ecouter":
                    detecteur.ecouter(valeur)
                elif commande := detecteur.pousser(valeur):
                    dire(commande=commande)
            except Exception as e:
                dire(erreur=f"détecteur : {e}")

    def mains():
        boutons, panne, fin_lecture = None, None, None
        absences = 0
        try:
            boutons = fabrique_boutons()
        except Exception as e:
            panne = str(e)
        while True:
            try:
                message = actions.get(timeout=0.5 if fin_lecture else None)
            except queue.Empty:
                try:
                    absences = 0 if boutons.lecture_en_cours() else absences + 1
                except Exception:
                    absences += 1
                if absences >= 2 or time.monotonic() > fin_lecture:
                    fin_lecture = None
                    dire(evenement="lecture_finie")
                continue
            if message is None:
                return
            faire, ident = message.get("faire"), message.get("id")
            try:
                if panne:
                    raise RuntimeError(panne)
                texte = None
                if faire in FAIRE:
                    texte = getattr(boutons, faire)()
                elif faire != "etat":
                    raise RuntimeError("demande inconnue")
                if faire == "lire_reponse":
                    fin_lecture, absences = time.monotonic() + LECTURE_MAX, 0
                elif faire == "couper_lecture":
                    fin_lecture = None
                dire(id=ident, ok=True, **({} if texte is None else {"texte": texte}))
            except Exception as e:
                dire(id=ident, ok=False, erreur=str(e))

    def interface():
        # COM doit être initialisé dans le thread qui fait l'UI Automation.
        try:
            import uiautomation
            contexte = uiautomation.UIAutomationInitializerInThread()
        except ImportError:
            contexte = contextlib.nullcontext()
        with contexte:
            mains()

    fils = [threading.Thread(target=f, daemon=True) for f in (oreille, interface)]
    for fil in fils:
        fil.start()
    try:
        with ouvrir_micro(lambda son: sons.put(("son", son))):
            for ligne in entree:
                try:
                    message = json.loads(ligne)
                except ValueError:
                    continue
                if "ecouter" in message:
                    sons.put(("ecouter", message["ecouter"]))
                else:
                    actions.put(message)
    except Exception as e:
        dire(erreur=f"micro : {e}")
        raise SystemExit(1)
    finally:
        sons.put(None)
        actions.put(None)
        for fil in fils:
            fil.join(timeout=5)


def essai(peripherique):
    """Micro + détecteur seuls : chaque commande à tour de rôle n'écoute qu'elle."""
    from detecteur import Detecteur

    detecteurs = [Detecteur(), Detecteur()]
    for d, commande in zip(detecteurs, ("envoyer", "ta_gueule")):
        d.ecouter(commande)
    sons = queue.Queue()
    with micro(peripherique, sons.put):
        print("J'écoute « envoyer » x3 et « ta gueule » x3. Ctrl+C pour arrêter.")
        while True:
            son = sons.get()
            for d in detecteurs:
                if commande := d.pousser(son):
                    print("détecté :", commande, flush=True)


def main():
    for flux in (sys.stdin, sys.stdout, sys.stderr):
        flux.reconfigure(encoding="utf-8", errors="replace")
    options = argparse.ArgumentParser()
    for nom in ("--inspecter", "--ecouter", "--micros"):
        options.add_argument(nom, action="store_true")
    args = options.parse_args()
    with open(os.path.join(ICI, "config.json"), encoding="utf-8") as f:
        config = json.load(f)

    from boutons import Boutons

    if args.micros:
        import sounddevice as sd
        print(sd.query_devices())
    elif args.inspecter:
        Boutons(config).inspecter()
    elif args.ecouter:
        with contextlib.suppress(KeyboardInterrupt):
            essai(config["micro"])
    else:
        from detecteur import Detecteur
        servir(sys.stdin, sys.stdout, lambda: Boutons(config), Detecteur(),
               lambda recevoir: micro(config["micro"], recevoir))


if __name__ == "__main__":
    main()
