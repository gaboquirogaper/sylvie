//! Indicador «en llamada»: detecta si estás en una llamada de Zoom, Microsoft Teams, Google Meet
//! o Discord, para mostrar en el notch un puntito rojo con el tiempo que llevas.
//!
//! Cómo se detecta, sin conectar cuentas:
//! - Se le pregunta al sistema QUÉ APP está usando el micrófono (macOS 14.2 o más nuevo, y Windows).
//!   Teams y Discord: si lo usan ellas. Google Meet: si lo usa un navegador y hay una reunión abierta.
//! - Zoom en Mac: durante una reunión corre un proceso propio de Zoom ("CptHost").
//! - En macOS más viejo solo se sabe SI alguien usa el micrófono: se combina con la app abierta.
//! Nunca se escucha nada.

#![cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]

use std::{
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::navegador::PestanaLlamada;

#[derive(Clone, PartialEq)]
enum Origen {
    Zoom,
    Teams,
    Discord,
    /// La pestaña solo se conoce en Mac.
    Meet(Option<PestanaLlamada>),
}

#[derive(Clone, Serialize, PartialEq)]
pub struct Llamada {
    /// "Zoom", "Teams", "Discord" o "Google Meet"
    app: &'static str,
    /// Cuándo empezó (milisegundos desde 1970), para el cronómetro.
    desde: u64,
    /// ¿Se puede salir desde Sylvie? (En Mac: Zoom y Meet sí; Teams y Discord no)
    puede_salir: bool,
}

static ACTUAL: Mutex<Option<(Origen, Llamada)>> = Mutex::new(None);

fn ahora_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

// ── Mac: proceso abierto y micrófono en uso ─────────────────────

#[cfg(target_os = "macos")]
fn corriendo(proceso: &str) -> bool {
    std::process::Command::new("pgrep")
        .args(["-x", proceso])
        .output()
        .map(|s| s.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
mod audio {
    //! Pregunta a CoreAudio si el micrófono predeterminado está siendo usado por alguna app.
    use std::ffi::c_void;

    #[repr(C)]
    struct Direccion {
        selector: u32,
        alcance: u32,
        elemento: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyData(
            objeto: u32,
            direccion: *const Direccion,
            tam_calificador: u32,
            calificador: *const c_void,
            tam_dato: *mut u32,
            dato: *mut c_void,
        ) -> i32;
    }

    const fn cuatro(c: &[u8; 4]) -> u32 {
        ((c[0] as u32) << 24) | ((c[1] as u32) << 16) | ((c[2] as u32) << 8) | (c[3] as u32)
    }
    const SISTEMA: u32 = 1; // kAudioObjectSystemObject
    const ENTRADA_PREDETERMINADA: u32 = cuatro(b"dIn "); // kAudioHardwarePropertyDefaultInputDevice
    const EN_USO_EN_ALGUN_LADO: u32 = cuatro(b"gone"); // kAudioDevicePropertyDeviceIsRunningSomewhere
    const GLOBAL: u32 = cuatro(b"glob"); // kAudioObjectPropertyScopeGlobal
    // Desde macOS 14.2: la lista de programas que usan audio.
    const PROGRAMAS: u32 = cuatro(b"prs#"); // kAudioHardwarePropertyProcessObjectList
    const PROGRAMA_PID: u32 = cuatro(b"ppid"); // kAudioProcessPropertyPID
    const PROGRAMA_GRABANDO: u32 = cuatro(b"piri"); // kAudioProcessPropertyIsRunningInput

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyDataSize(
            objeto: u32,
            direccion: *const Direccion,
            tam_calificador: u32,
            calificador: *const c_void,
            tam_dato: *mut u32,
        ) -> i32;
    }
    extern "C" {
        fn proc_pidpath(pid: i32, texto: *mut c_void, tam: u32) -> i32;
    }

    /// Lee una propiedad que es un solo número de 32 bits.
    fn numero(objeto: u32, selector: u32) -> Option<u32> {
        let dir = Direccion { selector, alcance: GLOBAL, elemento: 0 };
        let mut dato: u32 = 0;
        let mut tam = std::mem::size_of::<u32>() as u32;
        let r = unsafe { AudioObjectGetPropertyData(objeto, &dir, 0, std::ptr::null(), &mut tam, &mut dato as *mut u32 as *mut c_void) };
        (r == 0).then_some(dato)
    }

    /// Rutas de los programas que usan el micrófono ahora (sin contar a Sylvie).
    /// None = este macOS no lo informa.
    pub fn usan_microfono() -> Option<Vec<String>> {
        let dir = Direccion { selector: PROGRAMAS, alcance: GLOBAL, elemento: 0 };
        let mut tam: u32 = 0;
        if unsafe { AudioObjectGetPropertyDataSize(SISTEMA, &dir, 0, std::ptr::null(), &mut tam) } != 0 || tam == 0 {
            return None;
        }
        let mut objetos = vec![0u32; tam as usize / std::mem::size_of::<u32>()];
        if unsafe { AudioObjectGetPropertyData(SISTEMA, &dir, 0, std::ptr::null(), &mut tam, objetos.as_mut_ptr() as *mut c_void) } != 0 {
            return None;
        }
        objetos.truncate(tam as usize / std::mem::size_of::<u32>());
        let mut rutas = Vec::new();
        for o in objetos {
            if numero(o, PROGRAMA_GRABANDO).unwrap_or(0) == 0 {
                continue;
            }
            let Some(pid) = numero(o, PROGRAMA_PID) else { continue };
            if pid == std::process::id() {
                continue;
            }
            let mut texto = [0u8; 4096];
            let n = unsafe { proc_pidpath(pid as i32, texto.as_mut_ptr() as *mut c_void, texto.len() as u32) };
            if n > 0 {
                rutas.push(String::from_utf8_lossy(&texto[..n as usize]).into_owned());
            }
        }
        Some(rutas)
    }

    pub fn microfono_en_uso() -> bool {
        unsafe {
            let mut dispositivo: u32 = 0;
            let mut tam = std::mem::size_of::<u32>() as u32;
            let dir = Direccion { selector: ENTRADA_PREDETERMINADA, alcance: GLOBAL, elemento: 0 };
            if AudioObjectGetPropertyData(SISTEMA, &dir, 0, std::ptr::null(), &mut tam, &mut dispositivo as *mut u32 as *mut c_void) != 0
                || dispositivo == 0
            {
                return false;
            }
            let mut en_uso: u32 = 0;
            let mut tam = std::mem::size_of::<u32>() as u32;
            let dir = Direccion { selector: EN_USO_EN_ALGUN_LADO, alcance: GLOBAL, elemento: 0 };
            AudioObjectGetPropertyData(dispositivo, &dir, 0, std::ptr::null(), &mut tam, &mut en_uso as *mut u32 as *mut c_void) == 0
                && en_uso != 0
        }
    }
}

/// Teams o Discord, según qué programa usa el micrófono (rutas en Mac, nombres en Windows).
fn origen_por_programa(programas: &[String]) -> Option<Origen> {
    let alguno = |textos: &[&str]| programas.iter().any(|p| textos.iter().any(|t| p.to_lowercase().contains(t)));
    if alguno(&["zoom.us.app/", "zoom"]) {
        Some(Origen::Zoom)
    } else if alguno(&["msteams", "ms-teams", "microsoft teams"]) {
        Some(Origen::Teams)
    } else if alguno(&["discord"]) {
        Some(Origen::Discord)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn detectar() -> Option<Origen> {
    if corriendo("CptHost") {
        return Some(Origen::Zoom);
    }
    match audio::usan_microfono() {
        Some(rutas) if rutas.is_empty() => None,
        Some(rutas) => match origen_por_programa(&rutas) {
            Some(Origen::Zoom) => None, // Zoom abierto pero sin reunión (la reunión se detecta arriba)
            Some(o) => Some(o),
            None => crate::navegador::pestana_meet().map(|p| Origen::Meet(Some(p))),
        },
        // macOS anterior a 14.2. Si es la propia Sylvie la que graba, no cuenta.
        None => {
            if crate::grabadora::grabando() || !audio::microfono_en_uso() {
                return None;
            }
            if corriendo("MSTeams") || corriendo("Microsoft Teams") {
                return Some(Origen::Teams);
            }
            crate::navegador::pestana_meet()
                .map(|p| Origen::Meet(Some(p)))
                .or_else(|| corriendo("Discord").then_some(Origen::Discord))
        }
    }
}

#[cfg(windows)]
fn titulo_de(origen: &Origen) -> impl Fn(&str) -> bool + '_ {
    move |t: &str| match origen {
        Origen::Zoom => t.starts_with("Zoom"),
        Origen::Teams => t.contains("Microsoft Teams"),
        Origen::Discord => t.ends_with("Discord"),
        // Las pestañas de Meet se llaman «Meet - abc-defg-hij» o «Meet: título».
        Origen::Meet(_) => t.starts_with("Meet"),
    }
}

#[cfg(windows)]
fn detectar() -> Option<Origen> {
    use crate::audio_windows::{usan_microfono, ventana_con};
    let programas = usan_microfono();
    if programas.is_empty() {
        return None;
    }
    origen_por_programa(&programas).or_else(|| ventana_con(titulo_de(&Origen::Meet(None))).map(|_| Origen::Meet(None)))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn detectar() -> Option<Origen> {
    None
}

fn nombre(o: &Origen) -> &'static str {
    match o {
        Origen::Zoom => "Zoom",
        Origen::Teams => "Teams",
        Origen::Discord => "Discord",
        Origen::Meet(_) => "Google Meet",
    }
}

/// Revisa cada 3 segundos y avisa con "llamada" (Llamada o null) cuando cambia.
pub fn iniciar(app: AppHandle) {
    thread::spawn(move || loop {
        let detectada = detectar();
        let cambio = {
            let mut actual = ACTUAL.lock().unwrap();
            let mismo_tipo = match (&*actual, &detectada) {
                (Some((a, _)), Some(b)) => std::mem::discriminant(a) == std::mem::discriminant(b),
                (None, None) => true,
                _ => false,
            };
            if mismo_tipo {
                // Misma llamada: actualiza la pestaña de Meet por si se movió, sin reiniciar el tiempo.
                if let (Some((o, _)), Some(d)) = (actual.as_mut(), detectada) {
                    *o = d;
                }
                None
            } else {
                *actual = detectada.map(|o| {
                    let ll = Llamada { app: nombre(&o), desde: ahora_ms(), puede_salir: cfg!(target_os = "macos") && matches!(o, Origen::Zoom | Origen::Meet(_)) };
                    (o, ll)
                });
                Some(actual.as_ref().map(|(_, l)| l.clone()))
            }
        };
        if let Some(estado) = cambio {
            if estado.is_none() {
                crate::mezclador::soltar_microfono(); // terminó la llamada: que el micrófono no quede silenciado
            }
            let _ = app.emit("llamada", estado);
        }
        thread::sleep(Duration::from_secs(3));
    });
}

/// La llamada en curso (al abrir Sylvie).
#[tauri::command]
pub fn llamada_actual() -> Option<Llamada> {
    ACTUAL.lock().unwrap().as_ref().map(|(_, l)| l.clone())
}

#[cfg(target_os = "macos")]
fn abrir_mac(id: &str) -> bool {
    std::process::Command::new("open").args(["-b", id]).status().map(|s| s.success()).unwrap_or(false)
}

/// Trae la llamada al frente.
#[tauri::command]
pub fn llamada_volver() -> Result<(), String> {
    let origen = ACTUAL.lock().unwrap().as_ref().map(|(o, _)| o.clone()).ok_or("Ya no estás en una llamada.")?;
    #[cfg(target_os = "macos")]
    {
        let ok = match &origen {
            Origen::Zoom => abrir_mac("us.zoom.xos"),
            Origen::Teams => abrir_mac("com.microsoft.teams2") || abrir_mac("com.microsoft.teams"),
            Origen::Discord => abrir_mac("com.hnc.Discord"),
            Origen::Meet(p) => p.as_ref().is_some_and(crate::navegador::mostrar_pestana),
        };
        if ok {
            return Ok(());
        }
    }
    #[cfg(windows)]
    if crate::audio_windows::ventana_con(titulo_de(&origen)).is_some_and(crate::audio_windows::traer_al_frente) {
        return Ok(());
    }
    let _ = origen;
    Err("No pude volver a la llamada.".into())
}

/// Sale de la llamada: en Meet cierra la pestaña; en Zoom cierra Zoom. (Teams y Discord no se pueden.)
#[tauri::command]
pub fn llamada_salir() -> Result<(), String> {
    let origen = ACTUAL.lock().unwrap().as_ref().map(|(o, _)| o.clone()).ok_or("Ya no estás en una llamada.")?;
    #[cfg(target_os = "macos")]
    {
        let ok = match &origen {
            Origen::Zoom => crate::musica::osascript("tell application \"zoom.us\" to quit").is_some(),
            Origen::Meet(p) => p.as_ref().is_some_and(crate::navegador::cerrar_pestana),
            Origen::Teams | Origen::Discord => return Err("Sal desde la ventana de la llamada.".into()),
        };
        if ok {
            return Ok(());
        }
    }
    let _ = origen;
    Err("No pude salir de la llamada.".into())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_la_app_del_microfono() {
        let v = |t: &str| vec![t.to_string()];
        assert!(origen_por_programa(&v("/Applications/Discord.app/Contents/Frameworks/Discord Helper (Renderer).app/x")) == Some(Origen::Discord));
        assert!(origen_por_programa(&v("/Applications/Microsoft Teams.app/Contents/MacOS/MSTeams")) == Some(Origen::Teams));
        assert!(origen_por_programa(&v("ms-teams")) == Some(Origen::Teams));
        assert!(origen_por_programa(&v("zoom")) == Some(Origen::Zoom));
        assert!(origen_por_programa(&v("/Applications/Google Chrome.app/Contents/x")).is_none());
    }
}
