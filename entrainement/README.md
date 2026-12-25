# L'oreille : entraînement du détecteur

Un petit réseau (97 000 paramètres, ONNX de 390 Ko) repère « envoyer » et « ta gueule » ; `detecteur.py`
ne déclenche qu'à la troisième occurrence d'affilée. C'est la référence d'entraînement et de mesure :
le mod exécute le même calcul en Rust (`compagnon/`). Tout s'entraîne sur 4 cœurs de CPU (environ 1 h 30).

## Refaire

    python -m venv venv && . venv/bin/activate
    pip install torch --index-url https://download.pytorch.org/whl/cpu
    pip install -r entrainement/requirements.txt
    python entrainement/donnees.py --travail entrainement/travail   # ~10 Go avec la suite
    python entrainement/entrainer.py --travail entrainement/travail
    python entrainement/evaluer.py --travail entrainement/travail   # règle les seuils dans compagnon/modele/modele.json

`entrainer.py` écrit `modele.onnx` ici et `modele.bin` + `modele.json` dans `compagnon/modele/`.
Il faut ensuite recompiler le compagnon (voir le README principal) pour embarquer le nouveau modèle.

## Ajouter ta voix (recommandé)

Sous Windows, avec le micro réellement utilisé : `mains-libres.exe --enregistrer` (20 prises de chaque commande
et 2 minutes de parole libre, dans `Documents\mains-libres\ma_voix`, chemin affiché à l'écran).
Ensuite `entrainer.py --ma-voix <ce dossier>`, puis `evaluer.py`.
Ces enregistrements ne doivent jamais être publiés (`ma_voix/` et les `.wav` sont ignorés par git).

## Sources et licences

| Source | Usage | Licence |
|---|---|---|
| Piper `fr_FR-siwis-medium` (rhasspy/piper-voices) | apprentissage | CC BY 4.0 |
| Piper `fr_FR-upmc-medium` (2 voix) | test seulement | CC BY-SA 4.0 |
| Kokoro-82M v1.0 (onnx-community), voix et mélanges de voix | apprentissage, réglage, test | Apache 2.0 |
| Multilingual LibriSpeech, français (facebook/multilingual_librispeech) | vraie parole | CC BY 4.0 |

Écartées : `mls-medium` (mots courts inintelligibles, vérifié avec Whisper), `tom` (AGPL), `gilles` (pas de licence trouvée).

## Résultats

**Les voix des essais positifs sont toutes synthétiques** (et souvent avec accent pour Kokoro). Rien n'a été
mesuré sur une voix humaine disant les commandes. Flux réel par `Detecteur.pousser`, voix jamais apprises :
6 voix Kokoro (48 triples par commande) et `upmc` (64 triples). Plage sur les 4 conditions
(propre, bruit 10 dB, téléphone 8 kHz, téléphone + bruit 15 dB).

| Mesure | envoyer | ta gueule |
|---|---|---|
| Détection 3×, voix Kokoro | 81–90 % | 90–96 % |
| Détection 3×, voix `upmc` | 59–67 % | 98–100 % |
| Objectif de 95 % en propre | **manqué** | manqué de peu (Kokoro : 90 %), atteint (`upmc`) |
| Déclenchement sur un ou deux | 0/42 | 0/42 |
| Jurons et phrases courantes | 0/196 | 0/196 |
| Mots proches répétés 3 fois (« ta gamelle »…) | 9/140 | 18/140 |
| Fausses alertes, 22,85 h de vraie parole | 0 | 1 (0,04/h) |
| La même parole en qualité téléphone | 2 (0,09/h) | 0 |

Le point faible est « envoyer ». Le levier suivant est d'ajouter sa propre voix (ci-dessus).
Les voix de test ont servi à orienter l'entraînement, le comptage et le choix final des seuils : ces chiffres
sont donc un peu optimistes.
