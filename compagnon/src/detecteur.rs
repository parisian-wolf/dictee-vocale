//! Repère « envoyer » ou « ta gueule » dits trois fois de suite.
//! Même calcul que entrainement/detecteur.py ; le réseau est celui de `Reseau` (entrainer.py).

pub const TRAME: usize = 400;
pub const PAS: usize = 160;
const NFFT: usize = 512;
pub const NMEL: usize = 40;
const BINS: usize = NFFT / 2 + 1;
pub const COMMANDES: [&str; 2] = ["envoyer", "ta_gueule"];

const POIDS: &[u8] = include_bytes!("../modele/modele.bin");
const REGLAGES: &str = include_str!("../modele/modele.json");

/// Log-mel des trames de 25 ms tous les 10 ms.
pub struct Frontal {
    banc: Vec<[f32; BINS]>,
    fenetre: [f32; TRAME],
    racines: Vec<(f32, f32)>,
}

impl Frontal {
    pub fn new() -> Self {
        let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
        let (bas, haut) = (mel(60.0), mel(7600.0));
        let hz: Vec<f64> = (0..NMEL + 2)
            .map(|i| bas + (haut - bas) * i as f64 / (NMEL + 1) as f64)
            .map(|m| 700.0 * (10f64.powf(m / 2595.0) - 1.0))
            .collect();
        let banc = (0..NMEL)
            .map(|m| {
                let (g, c, d) = (hz[m], hz[m + 1], hz[m + 2]);
                std::array::from_fn(|k| {
                    let f = k as f64 * 16000.0 / NFFT as f64;
                    ((f - g) / (c - g)).min((d - f) / (d - c)).max(0.0) as f32
                })
            })
            .collect();
        let tour = 2.0 * std::f64::consts::PI;
        let fenetre = std::array::from_fn(|n| (0.5 - 0.5 * (tour * n as f64 / (TRAME - 1) as f64).cos()) as f32);
        let racines = (0..NFFT / 2)
            .map(|k| {
                let a = -tour * k as f64 / NFFT as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .collect();
        Frontal { banc, fenetre, racines }
    }

    /// Une colonne : `x` compte TRAME échantillons dans [-1, 1].
    pub fn colonne(&self, x: &[f32]) -> [f32; NMEL] {
        let mut v = [(0f32, 0f32); NFFT];
        for i in 0..TRAME {
            v[i].0 = x[i] * self.fenetre[i];
        }
        // FFT radix 2 : permutation par bits inversés, puis papillons.
        for i in 0..NFFT {
            let j = i.reverse_bits() >> (usize::BITS - NFFT.trailing_zeros());
            if j > i {
                v.swap(i, j);
            }
        }
        let mut taille = 2;
        while taille <= NFFT {
            for debut in (0..NFFT).step_by(taille) {
                for k in 0..taille / 2 {
                    let (c, s) = self.racines[k * NFFT / taille];
                    let (a, b) = (v[debut + k], v[debut + k + taille / 2]);
                    let t = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                    v[debut + k] = (a.0 + t.0, a.1 + t.1);
                    v[debut + k + taille / 2] = (a.0 - t.0, a.1 - t.1);
                }
            }
            taille *= 2;
        }
        let p: [f32; BINS] = std::array::from_fn(|k| v[k].0 * v[k].0 + v[k].1 * v[k].1);
        std::array::from_fn(|m| {
            let e: f32 = self.banc[m].iter().zip(&p).map(|(a, b)| a * b).sum();
            (e + 1e-5).ln()
        })
    }
}

struct Conv {
    poids: Vec<f32>,
    biais: Vec<f32>,
    entrees: usize,
    sorties: usize,
    noyau: usize,
    pas: usize,
    groupes: usize,
}

impl Conv {
    /// `x` : canaux x temps, à plat. Bourrage (noyau - 1) / 2, puis ReLU.
    fn appliquer(&self, x: &[f32]) -> Vec<f32> {
        let t = x.len() / self.entrees;
        let bourrage = (self.noyau - 1) / 2;
        let ts = (t + 2 * bourrage - self.noyau) / self.pas + 1;
        let par_groupe = self.entrees / self.groupes;
        let mut y = vec![0f32; self.sorties * ts];
        for (o, ligne) in y.chunks_exact_mut(ts).enumerate() {
            if let Some(b) = self.biais.get(o) {
                ligne.fill(*b);
            }
            let premiere = o / (self.sorties / self.groupes) * par_groupe;
            for i in 0..par_groupe {
                let xi = &x[(premiere + i) * t..][..t];
                for k in 0..self.noyau {
                    let w = self.poids[(o * par_groupe + i) * self.noyau + k];
                    // indice d'entrée = s * pas + k - bourrage, gardé dans [0, t[
                    let debut = bourrage.saturating_sub(k).div_ceil(self.pas);
                    let fin = ((t + bourrage - k - 1) / self.pas + 1).min(ts);
                    if debut >= fin {
                        continue;
                    }
                    let depuis = &xi[debut * self.pas + k - bourrage..];
                    let cible = ligne[debut..fin].iter_mut();
                    if self.pas == 1 {
                        cible.zip(depuis).for_each(|(a, b)| *a += w * b);
                    } else {
                        cible.zip(depuis.iter().step_by(self.pas)).for_each(|(a, b)| *a += w * b);
                    }
                }
            }
        }
        y
    }
}

pub struct Reseau {
    convs: Vec<Conv>,
    tete: Vec<f32>,
    biais: [f32; 3],
}

impl Reseau {
    pub fn new() -> Self {
        let mut reste = POIDS.chunks_exact(4).map(|o| f32::from_le_bytes([o[0], o[1], o[2], o[3]]));
        let mut lire = |n: usize| {
            let v: Vec<f32> = reste.by_ref().take(n).collect();
            assert_eq!(v.len(), n, "modele.bin trop court");
            v
        };
        const C: usize = 112;
        let mut convs = Vec::new();
        let mut conv = |entrees, sorties, noyau, pas, groupes: usize, biais: bool| {
            convs.push(Conv {
                poids: lire(sorties * entrees / groupes * noyau),
                biais: lire(if biais { sorties } else { 0 }),
                entrees,
                sorties,
                noyau,
                pas,
                groupes,
            })
        };
        conv(NMEL, C, 5, 2, 1, true);
        for pas in [1, 2, 1, 2, 1] {
            conv(C, C, 9, pas, C, false);
            conv(C, C, 1, 1, 1, true);
        }
        conv(C, 32, 1, 1, 1, true);
        let tete = lire(3 * 480);
        let biais = lire(3).try_into().unwrap();
        assert!(reste.next().is_none(), "modele.bin trop long");
        Reseau { convs, tete, biais }
    }

    /// `mel` : NMEL x 120 trames, à plat -> probabilités (autre, envoyer, ta_gueule).
    pub fn probas(&self, mel: &[f32]) -> [f32; 3] {
        let moyenne = mel.iter().sum::<f32>() / mel.len() as f32;
        let mut x: Vec<f32> = mel.iter().map(|v| (v - moyenne) / 4.0).collect();
        for c in &self.convs {
            x = c.appliquer(&x);
            // pas de ReLU entre la convolution par canal et la convolution 1x1
            if c.groupes == 1 {
                x.iter_mut().for_each(|v| *v = v.max(0.0));
            }
        }
        let z: [f32; 3] = std::array::from_fn(|o| {
            let w = &self.tete[o * x.len()..][..x.len()];
            self.biais[o] + w.iter().zip(&x).map(|(a, b)| a * b).sum::<f32>()
        });
        let haut = z.iter().copied().fold(f32::MIN, f32::max);
        let e = z.map(|v| (v - haut).exp());
        let somme: f32 = e.iter().sum();
        e.map(|v| v / somme)
    }
}

#[derive(Clone, Copy)]
struct Seuils {
    seuil: f64,
    creux: f64,
}

/// Compte les pics séparés par un creux ; vrai au troisième d'affilée.
struct Decodeur {
    vu: Vec<u64>, // en trames de 10 ms
    arme: bool,
    crete: f64,
    fond: f64,
}

impl Decodeur {
    fn new() -> Self {
        Decodeur { vu: Vec::new(), arme: true, crete: 0.0, fond: 0.0 }
    }

    fn decoder(&mut self, p: f64, t: u64, c: Seuils, durees: [u64; 3]) -> bool {
        let [refractaire, ecart_max, total_max] = durees;
        if !self.arme {
            // dans un pic : on attend que la probabilité retombe nettement
            self.crete = self.crete.max(p);
            if p > c.creux * self.crete {
                return false;
            }
            self.arme = true;
            self.fond = p;
        }
        self.fond = self.fond.min(p);
        if p < c.seuil || p * c.creux < self.fond {
            return false;
        }
        if self.vu.last().is_some_and(|d| t - d < refractaire) {
            return false;
        }
        self.arme = false;
        self.crete = p;
        if self.vu.last().is_some_and(|d| t - d > ecart_max) {
            self.vu.clear();
        }
        self.vu.push(t);
        if self.vu.len() > 3 {
            self.vu.remove(0);
        }
        if self.vu.len() == 3 && self.vu[2] - self.vu[0] <= total_max {
            self.vu.clear();
            return true;
        }
        false
    }
}

/// Ce que le service demande au détecteur.
pub trait Oreille: Send + 'static {
    fn ecouter(&mut self, commande: Option<&str>) -> Result<(), String>;
    fn pousser(&mut self, pcm: &[i16]) -> Option<&'static str>;
}

impl Oreille for Detecteur {
    fn ecouter(&mut self, commande: Option<&str>) -> Result<(), String> {
        Detecteur::ecouter(self, commande)
    }
    fn pousser(&mut self, pcm: &[i16]) -> Option<&'static str> {
        Detecteur::pousser(self, pcm)
    }
}

pub struct Detecteur {
    frontal: Frontal,
    reseau: Reseau,
    trames: usize,
    saut: u64,
    durees: [u64; 3],
    seuils: [Seuils; 2],
    commande: Option<usize>,
    reste: Vec<f32>,
    mel: Vec<f32>, // NMEL x trames, à plat
    t: u64,
    decodeur: Decodeur,
}

impl Detecteur {
    pub fn new() -> Self {
        let r: serde_json::Value = serde_json::from_str(REGLAGES).expect("modele.json");
        let n = |v: &serde_json::Value| v.as_f64().expect("modele.json");
        let trames = n(&r["trames"]) as usize;
        let mut d = Detecteur {
            frontal: Frontal::new(),
            reseau: Reseau::new(),
            trames,
            saut: n(&r["saut"]) as u64,
            durees: ["refractaire", "ecart_max", "total_max"].map(|c| n(&r[c]) as u64),
            seuils: COMMANDES.map(|c| Seuils { seuil: n(&r["commandes"][c]["seuil"]), creux: n(&r["commandes"][c]["creux"]) }),
            commande: None,
            reste: Vec::new(),
            mel: Vec::new(),
            t: 0,
            decodeur: Decodeur::new(),
        };
        d.remettre(None);
        d
    }

    fn remettre(&mut self, commande: Option<usize>) {
        self.commande = commande;
        self.reste.clear();
        self.mel = vec![(1e-5f64).ln() as f32; NMEL * self.trames];
        self.t = 0;
        self.decodeur = Decodeur::new();
    }

    /// Choisit la commande attendue (None : sourd) et remet tout à zéro.
    pub fn ecouter(&mut self, commande: Option<&str>) -> Result<(), String> {
        let indice = match commande {
            None => None,
            Some(c) => Some(COMMANDES.iter().position(|x| *x == c).ok_or_else(|| format!("commande inconnue : {c}"))?),
        };
        self.remettre(indice);
        Ok(())
    }

    /// `pcm` : int16 mono 16 kHz, longueur libre.
    pub fn pousser(&mut self, pcm: &[i16]) -> Option<&'static str> {
        let commande = self.commande?;
        self.reste.extend(pcm.iter().map(|&v| v as f32 / 32768.0));
        let mut debut = 0;
        let mut resultat = None;
        while debut + TRAME <= self.reste.len() {
            let colonne = self.frontal.colonne(&self.reste[debut..debut + TRAME]);
            debut += PAS;
            for (ligne, v) in self.mel.chunks_exact_mut(self.trames).zip(colonne) {
                ligne.copy_within(1.., 0);
                ligne[self.trames - 1] = v;
            }
            self.t += 1;
            if self.t % self.saut == 0 {
                let p = self.reseau.probas(&self.mel)[commande + 1] as f64;
                if self.decodeur.decoder(p, self.t, self.seuils[commande], self.durees) {
                    resultat = Some(COMMANDES[commande]);
                }
            }
        }
        self.reste.drain(..debut);
        resultat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trois_pics_declenchent() {
        let (c, durees) = (Seuils { seuil: 0.1, creux: 0.85 }, [30, 220, 420]);
        let mut d = Decodeur::new();
        let n: Vec<bool> = (1..=3).map(|i| {
            d.decoder(0.0, i * 100 - 50, c, durees);
            d.decoder(0.9, i * 100, c, durees)
        }).collect();
        assert_eq!(n, [false, false, true]);
    }

    #[test]
    fn le_silence_ne_declenche_rien() {
        let mut d = Detecteur::new();
        d.ecouter(Some("envoyer")).unwrap();
        assert_eq!(d.pousser(&[0; 32000]), None);
        assert!(d.ecouter(Some("autre")).is_err());
    }
}
