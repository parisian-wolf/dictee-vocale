//! La boucle du service : JSON ligne par ligne sur l'entrée et la sortie standard.
//! Aucun son n'est enregistré ni envoyé.
use crate::boutons::{Boutons, Ecran, Res};
use crate::detecteur::Oreille;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LECTURE_MAX: Duration = Duration::from_secs(600);

pub struct Sortie<W: Write>(Arc<Mutex<W>>);

impl<W: Write> Clone for Sortie<W> {
    fn clone(&self) -> Self {
        Sortie(self.0.clone())
    }
}

impl<W: Write> Sortie<W> {
    pub fn new(w: W) -> Self {
        Sortie(Arc::new(Mutex::new(w)))
    }

    /// Une ligne JSON ; si le mod n'écoute plus, rien à faire.
    pub fn dire(&self, message: Value) {
        let mut w = self.0.lock().unwrap();
        let _ = writeln!(w, "{message}").and_then(|_| w.flush());
    }
}

pub enum Son {
    Ecouter(Value),
    Bloc(Vec<i16>),
}

fn faire<E: Ecran>(b: &mut Boutons<E>, quoi: &str) -> Res<Option<String>> {
    match quoi {
        "ouvrir_dictee" => b.ouvrir_dictee(),
        "fermer_dictee" => b.fermer_dictee(),
        "lire_brouillon" => return b.lire_brouillon().map(Some),
        "vider_brouillon" => b.vider_brouillon(),
        "lire_reponse" => b.lire_reponse(),
        "couper_lecture" => b.couper_lecture(),
        "etat" => Ok(()),
        _ => Err("demande inconnue".into()),
    }
    .map(|()| None)
}

/// `fabrique` est appelée dans le fil qui pilote l'interface (COM).
/// `ouvrir_micro` rend un objet qui garde le micro ouvert tant qu'il vit.
pub fn servir<E, W, G>(
    entree: impl BufRead,
    sortie: Sortie<W>,
    fabrique: impl FnOnce() -> Res<Boutons<E>> + Send + 'static,
    mut detecteur: impl Oreille,
    ouvrir_micro: impl FnOnce(Sender<Son>) -> Res<G>,
) -> Res<()>
where
    E: Ecran + 'static,
    W: Write + Send + 'static,
{
    let (sons, a_entendre) = channel::<Son>();
    let (actions, a_faire) = channel::<Value>();
    let (fini, attente) = channel::<()>();

    let (dit, fini_oreille) = (sortie.clone(), fini.clone());
    std::thread::spawn(move || {
        for element in a_entendre {
            match element {
                Son::Ecouter(v) => {
                    let r = match &v {
                        Value::Null => detecteur.ecouter(None),
                        Value::String(c) => detecteur.ecouter(Some(c)),
                        autre => Err(format!("commande inconnue : {autre}")),
                    };
                    if let Err(e) = r {
                        dit.dire(json!({"erreur": format!("détecteur : {e}")}));
                    }
                }
                Son::Bloc(pcm) => {
                    if let Some(commande) = detecteur.pousser(&pcm) {
                        dit.dire(json!({ "commande": commande }));
                    }
                }
            }
        }
        drop(fini_oreille);
    });

    let dit = sortie.clone();
    std::thread::spawn(move || {
        let _fini = fini;
        let mut boutons = fabrique();
        let mut fin_lecture: Option<Instant> = None;
        let mut absences = 0;
        loop {
            let message = match fin_lecture {
                None => a_faire.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(_) => a_faire.recv_timeout(Duration::from_millis(500)),
            };
            let message = match message {
                Ok(m) => m,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    let presente = boutons.as_mut().is_ok_and(|b| b.lecture_en_cours().unwrap_or(false));
                    absences = if presente { 0 } else { absences + 1 };
                    if absences >= 2 || fin_lecture.is_some_and(|f| Instant::now() > f) {
                        fin_lecture = None;
                        dit.dire(json!({"evenement": "lecture_finie"}));
                    }
                    continue;
                }
            };
            let quoi = message["faire"].as_str().unwrap_or("");
            let ident = &message["id"];
            let resultat = match &mut boutons {
                Ok(b) => faire(b, quoi),
                Err(panne) => Err(panne.clone()),
            };
            match resultat {
                Ok(texte) => {
                    if quoi == "lire_reponse" {
                        fin_lecture = Some(Instant::now() + LECTURE_MAX);
                        absences = 0;
                    } else if quoi == "couper_lecture" {
                        fin_lecture = None;
                    }
                    let mut r = json!({"id": ident, "ok": true});
                    if let Some(t) = texte {
                        r["texte"] = t.into();
                    }
                    dit.dire(r);
                }
                Err(e) => dit.dire(json!({"id": ident, "ok": false, "erreur": e})),
            }
        }
    });

    let micro = ouvrir_micro(sons.clone()).map_err(|e| {
        sortie.dire(json!({"erreur": format!("micro : {e}")}));
        e
    })?;
    for ligne in entree.split(b'\n') {
        let Ok(ligne) = ligne else { break };
        let Ok(Value::Object(mut message)) = serde_json::from_slice(&ligne) else { continue };
        match message.remove("ecouter") {
            Some(v) => drop(sons.send(Son::Ecouter(v))),
            None => drop(actions.send(Value::Object(message))),
        }
    }
    drop(micro);
    drop((sons, actions));
    // Les deux fils finissent leur travail ; au plus 5 s.
    let _ = attente.recv_timeout(Duration::from_secs(5));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boutons::{Config, CONFIG};
    use std::io::{BufReader, Read};
    use std::sync::mpsc::Receiver;

    /// Faux écran : des noms de boutons ; « presser » note le nom.
    #[derive(Default)]
    struct Faux {
        boutons: Vec<&'static str>,
        lectures: u32, // après « Read aloud », nombre de regards où le bouton d'arrêt est là
        champ: Option<&'static str>,
        presses: Arc<Mutex<Vec<String>>>,
    }

    impl Ecran for Faux {
        type El = String;
        fn boutons(&mut self) -> Res<Vec<(String, String)>> {
            let mut noms = self.boutons.clone();
            if self.lectures > 0 {
                self.lectures -= 1;
                noms.push("Stop reading");
            }
            Ok(noms.iter().map(|n| (n.to_string(), n.to_string())).collect())
        }
        fn champs(&mut self) -> Res<Vec<(String, String)>> {
            Ok(self.champ.map(|t| ("Prompt".to_string(), t.to_string())).into_iter().collect())
        }
        fn presser(&mut self, e: &String) -> Res<()> {
            self.lectures = u32::from(e == "Read aloud");
            self.presses.lock().unwrap().push(e.clone());
            Ok(())
        }
        fn devant(&mut self) -> Res<()> {
            Err("impossible de mettre Claude au premier plan".into())
        }
        fn ctrl_d(&mut self) -> Res<()> {
            panic!("Ctrl+D sans avoir Claude devant")
        }
        fn effacer(&mut self) -> Res<()> {
            panic!("effacement sans avoir Claude devant")
        }
        fn texte(&mut self, e: &String) -> Res<String> {
            Ok(e.clone())
        }
        fn focaliser(&mut self, _: &String) -> Res<bool> {
            Ok(true)
        }
        fn pause(&mut self, _: u64) {}
    }

    struct FauxDetecteur(bool);

    impl Oreille for FauxDetecteur {
        fn ecouter(&mut self, commande: Option<&str>) -> Res<()> {
            self.0 = commande.is_some();
            Ok(())
        }
        fn pousser(&mut self, _: &[i16]) -> Option<&'static str> {
            self.0.then_some("envoyer")
        }
    }

    /// Entrée alimentée au fil du test ; la fermer vaut fin de l'entrée standard.
    struct Tuyau(Receiver<String>, Vec<u8>);

    impl Read for Tuyau {
        fn read(&mut self, o: &mut [u8]) -> std::io::Result<usize> {
            if self.1.is_empty() {
                self.1 = self.0.recv().map(String::into_bytes).unwrap_or_default();
            }
            let n = o.len().min(self.1.len());
            o[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    #[derive(Clone, Default)]
    struct Tampon(Arc<Mutex<Vec<u8>>>);

    impl Write for Tampon {
        fn write(&mut self, o: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(o);
            Ok(o.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Tampon {
        fn lignes(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }
    }

    #[test]
    fn protocole() {
        let presses = Arc::new(Mutex::new(Vec::new()));
        let ecran = Faux { boutons: vec!["Read aloud"], champ: Some(" été envoyer "), presses: presses.clone(), ..Faux::default() };
        let (ecrire, lire) = channel();
        let (donner_micro, micro) = channel::<Sender<Son>>();
        let sortie = Tampon::default();
        let dit = Sortie::new(sortie.clone());
        let service = std::thread::spawn(move || {
            let config = Config::lire(CONFIG).unwrap();
            let entree = BufReader::new(Tuyau(lire, Vec::new()));
            servir(entree, dit, move || Ok(Boutons::new(ecran, config)), FauxDetecteur(false), move |s| {
                donner_micro.send(s.clone()).unwrap();
                Ok(())
            })
        });
        ecrire.send("pas du json\n3\n".to_string()).unwrap();
        for (i, quoi) in ["etat", "lire_brouillon", "ouvrir_dictee", "lire_reponse", "inconnue"].iter().enumerate() {
            ecrire.send(format!("{}\n", json!({"id": i, "faire": quoi}))).unwrap();
        }
        ecrire.send("{\"ecouter\": \"envoyer\"}\n".to_string()).unwrap();
        let son = micro.recv().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        son.send(Son::Bloc(vec![0; 160])).unwrap();
        drop(son);
        std::thread::sleep(Duration::from_millis(700));
        let fini = |l: &Value| l["evenement"] == "lecture_finie";
        assert!(!sortie.lignes().iter().any(fini), "une seule absence ne suffit pas");
        std::thread::sleep(Duration::from_millis(900));
        drop(ecrire); // fin de l'entrée : servir doit rendre la main
        service.join().unwrap().unwrap();

        let lignes = sortie.lignes();
        let reponse = |i: u64| lignes.iter().find(|l| l["id"] == i).unwrap().clone();
        assert_eq!(reponse(0), json!({"id": 0, "ok": true}));
        assert_eq!(reponse(1)["texte"], "été envoyer");
        // ni bouton de dictée ni premier plan : échec, sans Ctrl+D, et la boucle continue
        assert_eq!(reponse(2), json!({"id": 2, "ok": false, "erreur": "impossible de mettre Claude au premier plan"}));
        assert_eq!(reponse(3)["ok"], true);
        assert_eq!(reponse(4)["erreur"], "demande inconnue");
        assert!(lignes.contains(&json!({"commande": "envoyer"})));
        assert_eq!(lignes.iter().filter(|l| fini(l)).count(), 1);
        assert_eq!(*presses.lock().unwrap(), ["Read aloud"]);
    }

    #[test]
    fn noms_des_boutons() {
        let presses = Arc::new(Mutex::new(Vec::new()));
        let ecran = Faux {
            boutons: vec!["Allow", "Stop", "Read aloud", "Dictate", "Read aloud"],
            presses: presses.clone(),
            ..Faux::default()
        };
        let mut b = Boutons::new(ecran, Config::lire(CONFIG).unwrap());
        b.couper_lecture().unwrap(); // « Stop » seul n'est pas « arrêter la lecture »
        assert!(presses.lock().unwrap().is_empty());
        b.ouvrir_dictee().unwrap();
        b.ecran.boutons = vec!["Allow", "Écrire", " Terminer la dictée "];
        b.fermer_dictee().unwrap();
        assert_eq!(*presses.lock().unwrap(), ["Dictate", " Terminer la dictée "]);
        assert_eq!(b.vider_brouillon(), Err("zone de saisie introuvable".into()));
    }
}
