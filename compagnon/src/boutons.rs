//! Règles de pilotage de la fenêtre Claude : quel bouton presser, et les replis.
//! Tout ce qui touche au système passe par le trait `Ecran`.
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const CONFIG: &str = include_str!("../../mod/compagnon/config.json");

pub type Res<T> = Result<T, String>;

pub trait Ecran {
    type El;
    /// Boutons de la fenêtre Claude, avec leur nom.
    fn boutons(&mut self) -> Res<Vec<(String, Self::El)>>;
    /// Zones de saisie de la fenêtre Claude, avec leur nom.
    fn champs(&mut self) -> Res<Vec<(String, Self::El)>>;
    /// Action « Invoke » : jamais de souris.
    fn presser(&mut self, e: &Self::El) -> Res<()>;
    /// Met Claude au premier plan et le vérifie.
    fn devant(&mut self) -> Res<()>;
    fn ctrl_d(&mut self) -> Res<()>;
    /// Ctrl+A puis Suppr.
    fn effacer(&mut self) -> Res<()>;
    fn texte(&mut self, e: &Self::El) -> Res<String>;
    /// Donne le clavier à la zone ; faux si elle ne l'a pas.
    fn focaliser(&mut self, e: &Self::El) -> Res<bool>;
    fn pause(&mut self, millisecondes: u64) {
        std::thread::sleep(Duration::from_millis(millisecondes));
    }
}

#[derive(Clone)]
pub struct Config {
    /// Numéro ou bout de nom ; None : micro par défaut.
    pub micro: Option<String>,
    pub fenetre: Regex,
    boutons: Value,
    brouillon: Vec<Regex>,
}

fn motif(v: &str, sans_casse: bool) -> Res<Regex> {
    RegexBuilder::new(v).case_insensitive(sans_casse).build().map_err(|e| format!("motif {v} : {e}"))
}

fn motifs(v: &Value) -> Res<Vec<Regex>> {
    let liste = v.as_array().ok_or("liste de motifs attendue")?;
    liste.iter().map(|m| motif(m.as_str().ok_or("motif attendu")?, true)).collect()
}

impl Config {
    pub fn lire(texte: &str) -> Res<Config> {
        let v: Value = serde_json::from_str(texte.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        for liste in v["boutons"].as_object().ok_or("« boutons » manquant")?.values() {
            motifs(liste)?;
        }
        Ok(Config {
            micro: match &v["micro"] {
                Value::Null => None,
                Value::String(s) => Some(s.clone()),
                autre => Some(autre.to_string()),
            },
            fenetre: motif(v["fenetre"].as_str().ok_or("« fenetre » manquant")?, false)?,
            brouillon: motifs(&v["brouillon"])?,
            boutons: v["boutons"].clone(),
        })
    }
}

pub struct Boutons<E: Ecran> {
    pub ecran: E,
    config: Config,
    clavier: bool, // dictée ouverte par Ctrl+D
}

impl<E: Ecran> Boutons<E> {
    pub fn new(ecran: E, config: Config) -> Self {
        Boutons { ecran, config, clavier: false }
    }

    /// Pour chaque clé, le dernier bouton dont le nom correspond (motifs par priorité).
    fn chercher<const N: usize>(&mut self, cles: [&str; N]) -> Res<[Option<E::El>; N]> {
        let mut boutons: Vec<(String, Option<E::El>)> =
            self.ecran.boutons()?.into_iter().map(|(n, e)| (n, Some(e))).collect();
        let mut trouves: [Option<E::El>; N] = std::array::from_fn(|_| None);
        for (trouve, cle) in trouves.iter_mut().zip(cles) {
            for m in motifs(&self.config.boutons[cle])? {
                if let Some((_, e)) = boutons.iter_mut().rev().find(|(n, e)| e.is_some() && m.is_match(n.trim())) {
                    *trouve = e.take();
                    break;
                }
            }
        }
        Ok(trouves)
    }

    fn bouton(&mut self, cle: &str) -> Res<Option<E::El>> {
        let [b] = self.chercher([cle])?;
        Ok(b)
    }

    fn attendre(&mut self, cle: &str, secondes: u64) -> Res<Option<E::El>> {
        let fin = Instant::now() + Duration::from_secs(secondes);
        loop {
            let b = self.bouton(cle)?;
            if b.is_some() || Instant::now() > fin {
                return Ok(b);
            }
            self.ecran.pause(300);
        }
    }

    pub fn ouvrir_dictee(&mut self) -> Res<()> {
        let [fermer, ouvrir] = self.chercher(["fermer_dictee", "ouvrir_dictee"])?;
        if fermer.is_some() {
            return Ok(());
        }
        if let Some(b) = ouvrir {
            self.ecran.presser(&b)?;
            self.clavier = false;
            return Ok(());
        }
        self.ecran.devant()?;
        self.ecran.ctrl_d()?;
        self.clavier = true;
        if self.attendre("fermer_dictee", 2)?.is_none() {
            self.clavier = false;
            return Err("ni bouton de dictée ni effet de Ctrl+D".into());
        }
        Ok(())
    }

    pub fn fermer_dictee(&mut self) -> Res<()> {
        let [fermer, ouvrir] = self.chercher(["fermer_dictee", "ouvrir_dictee"])?;
        if let Some(b) = fermer {
            self.ecran.presser(&b)?;
        } else if ouvrir.is_none() {
            // bouton d'ouverture présent : déjà fermée
            if !self.clavier {
                return Err("bouton de fin de dictée introuvable".into());
            }
            self.ecran.devant()?;
            self.ecran.ctrl_d()?;
        }
        self.clavier = false;
        Ok(())
    }

    fn champ(&mut self) -> Res<E::El> {
        let mut champs = self.ecran.champs()?;
        let nomme = champs.iter().rposition(|(n, _)| self.config.brouillon.iter().any(|m| m.is_match(n.trim())));
        match nomme.or(champs.len().checked_sub(1)) {
            Some(i) => Ok(champs.swap_remove(i).1),
            None => Err("zone de saisie introuvable".into()),
        }
    }

    pub fn lire_brouillon(&mut self) -> Res<String> {
        let champ = self.champ()?;
        Ok(self.ecran.texte(&champ)?.trim().to_string())
    }

    pub fn vider_brouillon(&mut self) -> Res<()> {
        let champ = self.champ()?;
        let avant = self.ecran.texte(&champ)?;
        self.ecran.devant()?;
        let a_le_clavier = self.ecran.focaliser(&champ)?;
        if !a_le_clavier {
            return Err("zone de saisie sans le clavier".into());
        }
        self.ecran.effacer()?;
        self.ecran.pause(300);
        if !avant.trim().is_empty() && self.ecran.texte(&champ)?.trim() == avant.trim() {
            return Err("zone de saisie non vidée".into());
        }
        Ok(())
    }

    pub fn lire_reponse(&mut self) -> Res<()> {
        let b = self.attendre("lire", 5)?.ok_or("bouton de lecture introuvable")?;
        self.ecran.presser(&b)?;
        if self.attendre("arreter_lecture", 10)?.is_none() {
            return Err("lecture non détectée (pas de bouton d'arrêt)".into());
        }
        Ok(())
    }

    pub fn lecture_en_cours(&mut self) -> Res<bool> {
        Ok(self.bouton("arreter_lecture")?.is_some())
    }

    pub fn couper_lecture(&mut self) -> Res<()> {
        match self.bouton("arreter_lecture")? {
            Some(b) => self.ecran.presser(&b),
            None => Ok(()),
        }
    }
}
