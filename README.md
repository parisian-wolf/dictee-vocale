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
> Les noms des boutons de lecture (`mod/compagnon/config.json`) sont des suppositions à vérifier.

## Installer

Il faut Windows x64 et Claude Code 2.1.336 ou plus. Rien d'autre : ni Python, ni installeur.
Dans Claude Code :

```text
/plugin install mains-libres --marketplace parisian-wolf/dictee-vocale
/mains-libres
```

Le plugin contient un petit programme compagnon (`compagnon/mains-libres.exe`, écrit en Rust) qui écoute le micro
et appuie sur les boutons. Il n'est pas signé : Windows ou un antivirus peut le bloquer.

## Premier essai, dans l'ordre

Dans PowerShell, depuis le dossier du plugin installé (ou `mod\compagnon` dans une copie du dépôt) :

```powershell
.\mains-libres.exe --micros      # le casque est-il vu ?
.\mains-libres.exe --ecouter     # dire les commandes : sont-elles détectées ?
.\mains-libres.exe --inspecter   # noms réels des boutons de Claude
```

`--inspecter` est à lancer une fois avec la dictée ouverte et une fois pendant une lecture à voix haute.
On corrige ensuite le `config.json` voisin du programme, puis on essaie `/mains-libres`.
Autres options : `--enregistrer` (sa propre voix, voir `entrainement/`) et `--fichier x.wav`
(détecteur seul sur un WAV 16 kHz mono).

## Compiler

```sh
cd compagnon
cargo test
cargo build --release --target x86_64-pc-windows-gnu   # depuis Linux, avec mingw-w64
cp target/x86_64-pc-windows-gnu/release/mains-libres.exe ../mod/compagnon/
```

## Dossiers

- `mod/` : le mod (`hooks/`) et le compagnon compilé avec ses réglages (`compagnon/`).
- `compagnon/` : source Rust du compagnon ; le modèle (`modele/`) est embarqué dans le `.exe`.
- `entrainement/` : données, entraînement et mesures (Python, inutile pour utiliser le mod).
