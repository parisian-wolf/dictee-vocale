//! La partie Windows : UI Automation, clavier, micro, console.
use crate::boutons::{Ecran, Res};
use crate::son::Reechantillonneur;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use regex::Regex;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use windows::core::VARIANT;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList, SetConsoleOutputCP};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::*;

fn dire<T>(r: windows::core::Result<T>) -> Res<T> {
    r.map_err(|e| format!("Windows : {}", e.message()))
}

pub fn console_utf8() {
    unsafe {
        let _ = SetConsoleOutputCP(65001);
    }
}

/// Lancé sans console héritée : s'en détacher pour qu'aucune fenêtre noire ne reste.
pub fn lacher_console() {
    unsafe {
        if GetConsoleProcessList(&mut [0u32; 2]) == 1 {
            let _ = FreeConsole();
        }
    }
}

pub fn documents() -> Res<PathBuf> {
    unsafe {
        let p = dire(SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None))?;
        let chemin = p.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(p.0 as *const _));
        chemin.map(PathBuf::from)
    }
}

unsafe extern "system" fn noter(fenetre: HWND, liste: LPARAM) -> BOOL {
    (*(liste.0 as *mut Vec<HWND>)).push(fenetre);
    true.into()
}

pub struct Fenetre {
    auto: IUIAutomation,
    titre: Regex,
}

impl Fenetre {
    /// À appeler dans le fil qui s'en servira (initialise COM).
    pub fn new(titre: Regex) -> Res<Fenetre> {
        unsafe {
            dire(CoInitializeEx(None, COINIT_MULTITHREADED).ok())?;
            let auto = dire(CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))?;
            Ok(Fenetre { auto, titre })
        }
    }

    fn poignee(&self) -> Res<HWND> {
        let mut liste: Vec<HWND> = Vec::new();
        unsafe {
            dire(EnumWindows(Some(noter), LPARAM(&mut liste as *mut _ as isize)))?;
            for f in liste {
                let (mut classe, mut titre) = ([0u16; 64], [0u16; 256]);
                let c = GetClassNameW(f, &mut classe) as usize;
                let t = GetWindowTextW(f, &mut titre) as usize;
                if IsWindowVisible(f).as_bool()
                    && String::from_utf16_lossy(&classe[..c]) == "Chrome_WidgetWin_1"
                    && self.titre.is_match(&String::from_utf16_lossy(&titre[..t]))
                {
                    return Ok(f);
                }
            }
        }
        Err("fenêtre Claude introuvable".into())
    }

    /// Tous les contrôles d'un type, avec leurs propriétés, en un seul appel entre processus.
    fn controles(&self, type_: UIA_CONTROLTYPE_ID) -> Res<Vec<IUIAutomationElement>> {
        let fenetre = self.poignee()?;
        unsafe {
            let racine = dire(self.auto.ElementFromHandle(fenetre))?;
            let condition = dire(self.auto.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(type_.0)))?;
            let cache = dire(self.auto.CreateCacheRequest())?;
            for p in [UIA_NamePropertyId, UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId] {
                dire(cache.AddProperty(p))?;
            }
            // Chromium ne bâtit son arbre d'accessibilité qu'à la première demande : on insiste 3 s.
            for essai in 0.. {
                let trouves = dire(racine.FindAllBuildCache(TreeScope_Descendants, &condition, &cache))?;
                let n = dire(trouves.Length())?;
                if n > 0 || essai == 10 {
                    return (0..n).map(|i| dire(trouves.GetElement(i))).collect();
                }
                self.attendre(300);
            }
            unreachable!()
        }
    }

    fn attendre(&self, millisecondes: u64) {
        std::thread::sleep(std::time::Duration::from_millis(millisecondes));
    }

    fn nommes(&self, type_: UIA_CONTROLTYPE_ID) -> Res<Vec<(String, IUIAutomationElement)>> {
        let elements = self.controles(type_)?;
        Ok(elements.into_iter().map(|e| (unsafe { e.CachedName() }.map(|n| n.to_string()).unwrap_or_default(), e)).collect())
    }

    /// Noms des boutons ; pour les zones de saisie, jamais le texte.
    pub fn inspecter(&self) -> Res<()> {
        unsafe {
            for e in self.controles(UIA_ButtonControlTypeId)? {
                let (nom, id) = (dire(e.CachedName())?, dire(e.CachedAutomationId())?);
                println!("ButtonControl nom={:?} id={:?}", nom.to_string(), id.to_string());
            }
            for e in self.controles(UIA_EditControlTypeId)? {
                let (id, classe) = (dire(e.CachedAutomationId())?, dire(e.CachedClassName())?);
                println!("EditControl id={:?} classe={:?}", id.to_string(), classe.to_string());
            }
        }
        Ok(())
    }

    /// Enfonce les touches dans l'ordre puis les relâche à l'envers.
    fn accord(&self, touches: &[VIRTUAL_KEY]) -> Res<()> {
        let frappe = |k: VIRTUAL_KEY, relache: bool| {
            let mut drapeaux = if relache { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
            if k == VK_DELETE {
                drapeaux |= KEYEVENTF_EXTENDEDKEY;
            }
            let ki = KEYBDINPUT { wVk: k, dwFlags: drapeaux, ..Default::default() };
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
        };
        let mut suite: Vec<INPUT> = touches.iter().map(|&k| frappe(k, false)).collect();
        suite.extend(touches.iter().rev().map(|&k| frappe(k, true)));
        let envoyees = unsafe { SendInput(&suite, std::mem::size_of::<INPUT>() as i32) };
        if envoyees as usize != suite.len() {
            return Err("frappe refusée par Windows".into());
        }
        Ok(())
    }
}

impl Ecran for Fenetre {
    type El = IUIAutomationElement;

    fn boutons(&mut self) -> Res<Vec<(String, Self::El)>> {
        self.nommes(UIA_ButtonControlTypeId)
    }

    fn champs(&mut self) -> Res<Vec<(String, Self::El)>> {
        self.nommes(UIA_EditControlTypeId)
    }

    fn presser(&mut self, e: &Self::El) -> Res<()> {
        unsafe {
            let motif: IUIAutomationInvokePattern =
                e.GetCurrentPatternAs(UIA_InvokePatternId).map_err(|_| "bouton sans action Invoke")?;
            dire(motif.Invoke())
        }
    }

    fn devant(&mut self) -> Res<()> {
        let f = self.poignee()?;
        unsafe {
            if IsIconic(f).as_bool() {
                let _ = ShowWindow(f, SW_RESTORE);
            }
            let _ = SetForegroundWindow(f);
            self.attendre(200);
            if GetForegroundWindow() != f {
                return Err("impossible de mettre Claude au premier plan".into());
            }
        }
        Ok(())
    }

    fn ctrl_d(&mut self) -> Res<()> {
        self.accord(&[VK_CONTROL, VK_D])
    }

    fn effacer(&mut self) -> Res<()> {
        self.accord(&[VK_CONTROL, VK_A])?;
        self.accord(&[VK_DELETE])
    }

    fn texte(&mut self, e: &Self::El) -> Res<String> {
        unsafe {
            if let Ok(m) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                return Ok(dire(dire(m.DocumentRange())?.GetText(-1))?.to_string());
            }
            if let Ok(m) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                return Ok(dire(m.CurrentValue())?.to_string());
            }
        }
        Err("zone de saisie illisible".into())
    }

    fn focaliser(&mut self, e: &Self::El) -> Res<bool> {
        unsafe {
            dire(e.SetFocus())?;
            self.attendre(100);
            Ok(dire(e.CurrentHasKeyboardFocus())?.as_bool())
        }
    }
}

fn entrees() -> Res<Vec<(String, cpal::Device)>> {
    let liste = cpal::default_host().input_devices().map_err(|e| e.to_string())?;
    Ok(liste.map(|d| (d.name().unwrap_or_default(), d)).collect())
}

pub fn lister_micros() -> Res<()> {
    let defaut = cpal::default_host().default_input_device().and_then(|d| d.name().ok());
    let liste = entrees()?;
    if liste.is_empty() {
        println!("Aucun micro.");
    }
    for (i, (nom, _)) in liste.iter().enumerate() {
        println!("{i} {nom}{}", if Some(nom) == defaut.as_ref() { "  (par défaut)" } else { "" });
    }
    Ok(())
}

fn choisir(choix: Option<&str>) -> Res<cpal::Device> {
    let Some(choix) = choix else {
        return cpal::default_host().default_input_device().ok_or_else(|| "aucun micro".into());
    };
    let mut liste = entrees()?;
    let cherche = choix.to_lowercase();
    let i = choix.parse().ok().filter(|i: &usize| *i < liste.len());
    let i = i.or_else(|| liste.iter().position(|(nom, _)| nom.to_lowercase().contains(&cherche)));
    i.map(|i| liste.swap_remove(i).1).ok_or_else(|| format!("micro « {choix} » introuvable"))
}

fn flux<T>(
    micro: &cpal::Device,
    reglage: &cpal::StreamConfig,
    mut mettre: impl FnMut(Vec<f32>) + Send + 'static,
    perdu: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    use cpal::Sample;
    let canaux = reglage.channels as usize;
    // Le rappel audio ne fait que moyenner les canaux et mettre en file.
    let rappel = move |x: &[T], _: &cpal::InputCallbackInfo| {
        mettre(x.chunks_exact(canaux).map(|c| c.iter().map(|&v| f32::from_sample(v)).sum::<f32>() / canaux as f32).collect())
    };
    micro.build_input_stream(reglage, rappel, perdu, None)
}

/// Appelle `recevoir(int16 mono 16 kHz)` tant que le flux rendu vit.
pub fn micro(
    choix: Option<&str>,
    mut recevoir: impl FnMut(Vec<i16>) + Send + 'static,
    perdu: impl Fn(String) + Send + 'static,
) -> Res<cpal::Stream> {
    let micro = choisir(choix)?;
    let natif = micro.default_input_config().map_err(|e| e.to_string())?;
    let reglage = natif.config();
    let (mettre, file) = channel::<Vec<f32>>();
    let mut vers16k = Reechantillonneur::new(reglage.sample_rate.0);
    std::thread::spawn(move || file.into_iter().for_each(|bloc| recevoir(vers16k.pousser(&bloc))));
    let mettre = move |bloc| drop(mettre.send(bloc));
    let perdu = move |e: cpal::StreamError| perdu(e.to_string());
    let flux = match natif.sample_format() {
        cpal::SampleFormat::F32 => flux::<f32>(&micro, &reglage, mettre, perdu),
        cpal::SampleFormat::I16 => flux::<i16>(&micro, &reglage, mettre, perdu),
        cpal::SampleFormat::U16 => flux::<u16>(&micro, &reglage, mettre, perdu),
        cpal::SampleFormat::I32 => flux::<i32>(&micro, &reglage, mettre, perdu),
        autre => return Err(format!("format audio non géré : {autre}")),
    }
    .map_err(|e| e.to_string())?;
    flux.play().map_err(|e| e.to_string())?;
    Ok(flux)
}
