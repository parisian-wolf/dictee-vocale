# dictée vocale : le mod « mains libres »

Travailler à la voix dans l'onglet Code de Claude Desktop (Windows), loin du clavier.

La dictée et la lecture à voix haute sont celles de l'application. Le mod ajoute un petit modèle local
qui ne reconnaît que deux commandes, chacune dite **trois fois** :

| Commande | Quand elle est écoutée | Effet |
|---|---|---|
| « envoyer » | dictée ouverte | ferme la dictée, retire la commande du brouillon, envoie |
| « ta gueule » | Claude travaille ou parle | arrête le tour ou coupe la voix, puis rouvre la dictée |

À la fin d'un tour, le mod appuie sur le bouton de lecture, puis rouvre la dictée quand la lecture est finie.

- Inactif par défaut : `/mains-libres` l'active et le coupe.
- Rien ne part sans la commande vocale. Le mod ne répond jamais à une demande de permission.
- Le son reste sur le PC et n'est jamais enregistré.

> **État : prototype, jamais essayé sur un vrai PC.** Le code passe ses tests sous Linux avec de faux boutons.
> Les noms des boutons de lecture (`mod/oreille/config.json`) sont des suppositions à vérifier.

## Installer

Il faut Windows x64, Python 3.10 ou plus et Claude Code 2.1.336 ou plus.

```powershell
git clone https://github.com/parisian-wolf/dictee-vocale
cd dictee-vocale
powershell -ExecutionPolicy Bypass -File mod\installer.ps1
```

Puis, dans Claude Code :

```text
/plugin install mains-libres --marketplace parisian-wolf/dictee-vocale
/mains-libres
```

## Premier essai, dans l'ordre

```powershell
$py = "$env:LOCALAPPDATA\mains-libres\venv\Scripts\python.exe"
& $py mod\oreille\oreille.py --micros      # le casque est-il vu ?
& $py mod\oreille\oreille.py --ecouter     # dire les commandes : sont-elles détectées ?
& $py mod\oreille\oreille.py --inspecter   # noms réels des boutons de Claude
```

`--inspecter` est à lancer une fois avec la dictée ouverte et une fois pendant une lecture à voix haute.
On corrige ensuite `config.json`, puis on essaie `/mains-libres`.

## Dossiers

- `mod/` : le mod (`hooks/`) et son assistant Python (`oreille/`).
- `entrainement/` : données, entraînement, mesures et enregistrement de sa propre voix.
- `tests/` : tests de l'assistant.
