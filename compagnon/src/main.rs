use mains_libres::boutons::Res;
use mains_libres::detecteur::{Detecteur, COMMANDES};
use mains_libres::son::{lire_wav, FREQUENCE};

fn detecteur(commande: &str) -> Res<Detecteur> {
    let mut d = Detecteur::new();
    d.ecouter(Some(commande))?;
    Ok(d)
}

/// Détecteur seul sur un WAV, pour les deux commandes : « commande secondes ».
fn fichier(chemin: &str) -> Res<()> {
    let x = lire_wav(chemin.as_ref()).map_err(|e| format!("{chemin} : {e}"))?;
    for commande in COMMANDES {
        let mut d = detecteur(commande)?;
        for (i, bloc) in x.chunks(160).enumerate() {
            if d.pousser(bloc).is_some() {
                println!("{commande} {:.2}", (i * 160 + bloc.len()) as f64 / FREQUENCE as f64);
            }
        }
    }
    Ok(())
}

/// config.json à côté du .exe, sinon la copie embarquée.
#[cfg(windows)]
fn config() -> Res<mains_libres::boutons::Config> {
    use mains_libres::boutons::{Config, CONFIG};
    let voisin = std::env::current_exe().ok().map(|p| p.with_file_name("config.json"));
    let texte = match voisin.map(std::fs::read_to_string) {
        Some(Ok(t)) => t,
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("config.json : {e}")),
        _ => CONFIG.to_string(),
    };
    Config::lire(&texte).map_err(|e| format!("config.json : {e}"))
}

#[cfg(not(windows))]
fn windows_seulement(_: Option<&str>) -> Res<()> {
    Err("le micro et les boutons ne fonctionnent que sous Windows".into())
}

#[cfg(windows)]
fn windows_seulement(option: Option<&str>) -> Res<()> {
    use mains_libres::boutons::Boutons;
    use mains_libres::service::{servir, Son, Sortie};
    use mains_libres::windows_os::*;
    use serde_json::json;

    let config = config()?;
    let micro_voulu = config.micro.clone();
    let choix = micro_voulu.as_deref();
    let perdu = |e: String| {
        eprintln!("micro perdu : {e}");
        std::process::exit(1)
    };
    match option {
        None => {
            lacher_console();
            let sortie = Sortie::new(std::io::stdout());
            let dit = sortie.clone();
            servir(
                std::io::stdin().lock(),
                sortie,
                move || Ok(Boutons::new(Fenetre::new(config.fenetre.clone())?, config)),
                Detecteur::new(),
                |sons| {
                    micro(choix, move |x| drop(sons.send(Son::Bloc(x))), move |e| {
                        dit.dire(json!({"erreur": format!("micro : {e}")}));
                        perdu(e)
                    })
                },
            )
        }
        Some("--micros") => lister_micros(),
        Some("--inspecter") => Fenetre::new(config.fenetre)?.inspecter(),
        Some("--ecouter") => {
            let mut detecteurs = [detecteur(COMMANDES[0])?, detecteur(COMMANDES[1])?];
            let _flux = micro(
                choix,
                move |x| {
                    for d in &mut detecteurs {
                        if let Some(commande) = d.pousser(&x) {
                            println!("détecté : {commande}");
                        }
                    }
                },
                perdu,
            )?;
            println!("J'écoute « envoyer » x3 et « ta gueule » x3. Ctrl+C pour arrêter.");
            loop {
                std::thread::park();
            }
        }
        Some("--enregistrer") => enregistrer(choix),
        Some(_) => unreachable!(),
    }
}

/// 20 prises de chaque commande et 2 minutes de parole libre, pour entrainer.py --ma-voix.
#[cfg(windows)]
fn enregistrer(choix: Option<&str>) -> Res<()> {
    use mains_libres::son::ecrire_wav;
    use mains_libres::windows_os::{documents, micro};
    use std::sync::{Arc, Mutex};

    let dossier = documents()?.join("mains-libres").join("ma_voix");
    std::fs::create_dir_all(&dossier).map_err(|e| e.to_string())?;
    let pris = Arc::new(Mutex::new(Vec::new()));
    let tampon = pris.clone();
    let _flux = micro(
        choix,
        move |x| tampon.lock().unwrap().extend(x),
        |e| {
            eprintln!("micro perdu : {e}");
            std::process::exit(1)
        },
    )?;
    let entree = |invite: &str| -> Res<()> {
        println!("{invite}");
        match std::io::stdin().read_line(&mut String::new()) {
            Ok(0) | Err(_) => Err("enregistrement interrompu".into()),
            Ok(_) => Ok(()),
        }
    };
    let sauver = |nom: String, x: &[i16]| ecrire_wav(&dossier.join(nom), x).map_err(|e| e.to_string());

    println!("Enregistrements dans {}", dossier.display());
    println!("Utilise le micro (casque) que tu prendras vraiment. Varie le ton et le débit,");
    println!("avec une courte pause entre les trois répétitions.");
    for (nom, phrase) in [("envoyer", "envoyer, envoyer, envoyer"), ("ta_gueule", "ta gueule, ta gueule, ta gueule")] {
        for i in 1..=20 {
            entree(&format!("\n{i}/20 — « {phrase} » : Entrée pour démarrer"))?;
            pris.lock().unwrap().clear();
            entree("   ... parle, puis Entrée")?;
            sauver(format!("{nom}_{i:02}.wav"), &pris.lock().unwrap())?;
        }
    }
    entree("\nMaintenant 2 minutes de parole libre, SANS les commandes. Entrée pour démarrer")?;
    pris.lock().unwrap().clear();
    println!("Arrêt automatique dans 2 minutes.");
    std::thread::sleep(std::time::Duration::from_secs(120));
    sauver("libre.wav".into(), &pris.lock().unwrap())?;
    println!("Terminé : {}", dossier.display());
    Ok(())
}

fn lancer() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    mains_libres::windows_os::console_utf8();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["--fichier", chemin] => fichier(chemin),
        [] => windows_seulement(None),
        [o @ ("--micros" | "--ecouter" | "--inspecter" | "--enregistrer")] => windows_seulement(Some(o)),
        _ => Err("usage : mains-libres [--micros | --ecouter | --inspecter | --enregistrer | --fichier x.wav]".into()),
    }
}

fn main() {
    if let Err(e) = lancer() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
