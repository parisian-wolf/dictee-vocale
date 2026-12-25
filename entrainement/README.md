# L'oreille : entraînement du détecteur

Un petit réseau (97 000 paramètres, ONNX de 390 Ko) repère « envoyer » et « ta gueule » ; `detecteur.py`
ne déclenche qu'à la troisième occurrence d'affilée. Tout s'entraîne sur 4 cœurs de CPU (environ 1 h 30).

## Refaire

    python -m venv venv && . venv/bin/activate
    pip install torch --index-url https://download.pytorch.org/whl/cpu
    pip install -r entrainement/requirements.txt
    python entrainement/donnees.py --travail entrainement/travail   # ~10 Go avec la suite
    python entrainement/entrainer.py --travail entrainement/travail
    python entrainement/evaluer.py --travail entrainement/travail   # règle les seuils dans modele.json

## Ajouter ta voix (recommandé)

Sous Windows, avec le micro réellement utilisé : `pip install sounddevice numpy` puis
`python entrainement/enregistrer.py` (20 prises de chaque commande et 2 minutes de parole libre).
Ensuite `entrainer.py --ma-voix entrainement/ma_voix`, puis `evaluer.py`.
Le dossier `ma_voix/` est ignoré par git : il ne doit jamais être publié.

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

> Tableau en cours de mise à jour : le comptage des trois occurrences vient d'être corrigé et la mesure
> finale tourne encore.
