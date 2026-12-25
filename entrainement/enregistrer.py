"""À lancer sous Windows : enregistre ta voix dans ma_voix/ (WAV 16 kHz mono).

pip install sounddevice numpy
python enregistrer.py
"""
import os, wave

import sounddevice as sd

F, DOSSIER = 16000, os.path.join(os.path.dirname(os.path.abspath(__file__)), "ma_voix")


def sauver(nom, x):
    with wave.open(os.path.join(DOSSIER, nom), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(F)
        w.writeframes(x.tobytes())


def prise():
    """Enregistre jusqu'à la prochaine pression sur Entrée."""
    blocs = []
    with sd.InputStream(F, channels=1, dtype="int16", callback=lambda d, *a: blocs.append(bytes(d))):
        input("   ... parle, puis Entrée ")
    return memoryview(b"".join(blocs))


os.makedirs(DOSSIER, exist_ok=True)
print("Utilise le micro (casque) que tu prendras vraiment. Varie le ton et le débit,")
print("avec une courte pause entre les trois répétitions.")
for fichier, phrase in (("envoyer", "envoyer, envoyer, envoyer"), ("ta_gueule", "ta gueule, ta gueule, ta gueule")):
    for i in range(1, 21):
        input(f"\n{i}/20 — « {phrase} » : Entrée pour démarrer ")
        sauver(f"{fichier}_{i:02d}.wav", prise())
input("\nMaintenant 2 minutes de parole libre, SANS les commandes. Entrée pour démarrer ")
print("Arrêt automatique dans 2 minutes.")
x = sd.rec(120 * F, F, channels=1, dtype="int16")
sd.wait()
sauver("libre.wav", x)
print("Terminé :", DOSSIER)
