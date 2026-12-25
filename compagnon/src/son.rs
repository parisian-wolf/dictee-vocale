//! Rééchantillonnage vers 16 kHz et fichiers WAV.
use std::io;
use std::path::Path;

pub const FREQUENCE: u32 = 16000;
const DEMI: usize = 64; // demi-longueur du filtre, en échantillons d'entrée à 48 kHz

/// Filtre passe-bas (sinc fenêtré) qui garde son état d'un bloc à l'autre.
pub struct Reechantillonneur {
    pas: usize,    // entrée consommée par sortie, en 1/phases
    phases: usize,
    demi: usize,
    table: Vec<f32>, // phases x 2*demi
    tampon: Vec<f32>,
    position: usize, // prochaine sortie, en 1/phases d'échantillon d'entrée
}

impl Reechantillonneur {
    pub fn new(entree: u32) -> Self {
        let (mut a, mut b) = (entree, FREQUENCE);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (pas, phases) = ((entree / a) as usize, (FREQUENCE / a) as usize);
        if pas == phases {
            return Reechantillonneur { pas, phases, demi: 0, table: Vec::new(), tampon: Vec::new(), position: 0 };
        }
        let demi = (DEMI * entree as usize / 48000).max(16);
        // coupure à 7,6 kHz (haut du banc mel), rapportée à la fréquence d'entrée
        let coupure = 2.0 * 7600f64.min(0.475 * entree as f64) / entree as f64;
        let mut table = Vec::with_capacity(phases * 2 * demi);
        for phase in 0..phases {
            let ligne: Vec<f64> = (0..2 * demi)
                .map(|j| {
                    let d = (demi - 1) as f64 - j as f64 + phase as f64 / phases as f64;
                    let x = std::f64::consts::PI * coupure * d;
                    let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                    sinc * (0.5 + 0.5 * (std::f64::consts::PI * d / demi as f64).cos())
                })
                .collect();
            let somme: f64 = ligne.iter().sum();
            table.extend(ligne.iter().map(|v| (v / somme) as f32));
        }
        Reechantillonneur { pas, phases, demi, table, tampon: vec![0.0; demi - 1], position: 0 }
    }

    /// `x` : mono dans [-1, 1] à la fréquence d'entrée -> int16 16 kHz.
    pub fn pousser(&mut self, x: &[f32]) -> Vec<i16> {
        let entier = |v: f32| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        if self.demi == 0 {
            return x.iter().map(|&v| entier(v)).collect();
        }
        self.tampon.extend_from_slice(x);
        let largeur = 2 * self.demi;
        let mut sortie = Vec::new();
        while self.position / self.phases + largeur <= self.tampon.len() {
            let (i, phase) = (self.position / self.phases, self.position % self.phases);
            let filtre = &self.table[phase * largeur..][..largeur];
            let v = filtre.iter().zip(&self.tampon[i..i + largeur]).map(|(a, b)| a * b).sum();
            sortie.push(entier(v));
            self.position += self.pas;
        }
        let fini = (self.position / self.phases).min(self.tampon.len());
        self.tampon.drain(..fini);
        self.position -= fini * self.phases;
        sortie
    }
}

pub fn ecrire_wav(chemin: &Path, x: &[i16]) -> io::Result<()> {
    let taille = (x.len() * 2) as u32;
    let mut o = Vec::with_capacity(44 + x.len() * 2);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + taille).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0001_0001, FREQUENCE, FREQUENCE * 2, 0x0010_0002] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    o.extend_from_slice(b"data");
    o.extend_from_slice(&taille.to_le_bytes());
    o.extend(x.iter().flat_map(|v| v.to_le_bytes()));
    std::fs::write(chemin, o)
}

/// WAV PCM 16 bits, 16 kHz, mono.
pub fn lire_wav(chemin: &Path) -> Result<Vec<i16>, String> {
    let o = std::fs::read(chemin).map_err(|e| e.to_string())?;
    let refus = || "il faut un WAV PCM 16 bits, 16 kHz, mono".to_string();
    if o.len() < 12 || &o[..4] != b"RIFF" || &o[8..12] != b"WAVE" {
        return Err(refus());
    }
    let (mut i, mut format_vu) = (12, false);
    while i + 8 <= o.len() {
        let taille = u32::from_le_bytes([o[i + 4], o[i + 5], o[i + 6], o[i + 7]]) as usize;
        let bloc = &o[i + 8..(i + 8).saturating_add(taille).min(o.len())];
        match &o[i..i + 4] {
            b"fmt " if bloc.len() >= 16 => {
                let mot = |j: usize| u16::from_le_bytes([bloc[j], bloc[j + 1]]);
                let frequence = u32::from_le_bytes([bloc[4], bloc[5], bloc[6], bloc[7]]);
                format_vu = mot(2) == 1 && frequence == FREQUENCE && mot(14) == 16;
            }
            b"data" if format_vu => return Ok(bloc.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]])).collect()),
            _ => {}
        }
        i += 8 + taille + taille % 2;
    }
    Err(refus())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sinus(frequence: f64, entree: u32) -> Vec<f32> {
        (0..entree).map(|n| (0.5 * (2.0 * std::f64::consts::PI * frequence * n as f64 / entree as f64).sin()) as f32).collect()
    }

    fn efficace(x: &[i16]) -> f64 {
        (x.iter().map(|&v| (v as f64 / 32768.0).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn passe_bas_et_blocs() {
        for entree in [48000, 44100] {
            let garde = Reechantillonneur::new(entree).pousser(&sinus(1000.0, entree));
            assert!((garde.len() as i64 - 16000).abs() < 100);
            assert!((efficace(&garde) - 0.3536).abs() < 0.005);
            // 12 kHz se replierait sur 4 kHz sans filtre
            assert!(efficace(&Reechantillonneur::new(entree).pousser(&sinus(12000.0, entree))[100..]) < 0.002);
            let mut r = Reechantillonneur::new(entree);
            let morceaux: Vec<i16> = sinus(1000.0, entree).chunks(441).flat_map(|b| r.pousser(b)).collect();
            assert_eq!(morceaux, garde);
        }
    }

    #[test]
    fn wav_aller_retour() {
        let p = std::env::temp_dir().join(format!("mains-libres-{}.wav", std::process::id()));
        ecrire_wav(&p, &[1, -2, 3]).unwrap();
        assert_eq!(lire_wav(&p).unwrap(), [1, -2, 3]);
        std::fs::remove_file(p).unwrap();
    }
}
