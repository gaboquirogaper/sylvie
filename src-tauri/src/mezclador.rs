//! Mezclador de volumen: el general, el micrófono y las apps que suenan.
//!
//! - Windows: usa el mezclador del propio sistema, así que aparece CUALQUIER app que esté sonando.
//! - Mac: macOS no deja cambiar el volumen de cada app desde afuera. Se controla el volumen
//!   general, el micrófono y las apps que traen su propio volumen por la vía oficial
//!   (Spotify, Música y YouTube en el navegador).
//!
//! Silenciar el micrófono aquí lo silencia para todas las apps a la vez (Meet, Zoom, Teams, Discord…).

use serde::Serialize;

#[derive(Clone, Serialize, PartialEq, Debug)]
pub struct Canal {
    /// "salida", "mic" o "app:<nombre>"
    pub id: String,
    pub nombre: String,
    /// 0 a 100
    pub volumen: u8,
    pub silencio: bool,
}

#[derive(Serialize)]
pub struct Mezcla {
    canales: Vec<Canal>,
    /// true = el sistema permite el volumen de cualquier app (Windows)
    completo: bool,
}

/// El micrófono, si Sylvie lo puede controlar.
pub fn microfono() -> Option<Canal> {
    sistema::canales().into_iter().find(|c| c.id == "mic")
}

pub fn silenciar_microfono(silencio: bool) -> Result<(), String> {
    sistema::silenciar("mic", silencio)
}

/// Al cerrar Sylvie (o al terminar la llamada): si el micrófono quedó silenciado por Sylvie, lo devuelve.
pub fn soltar_microfono() {
    if sistema::silenciado_por_sylvie() {
        let _ = silenciar_microfono(false);
    }
}

async fn aparte<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn mezclador() -> Result<Mezcla, String> {
    let canales = aparte(sistema::canales).await?;
    Ok(Mezcla { canales, completo: cfg!(windows) })
}

#[tauri::command]
pub async fn mezclador_volumen(id: String, volumen: u8) -> Result<(), String> {
    aparte(move || sistema::volumen(&id, volumen.min(100))).await?
}

#[tauri::command]
pub async fn mezclador_silenciar(id: String, silencio: bool) -> Result<(), String> {
    aparte(move || sistema::silenciar(&id, silencio)).await?
}

#[tauri::command]
pub async fn microfono_estado() -> Option<bool> {
    aparte(|| microfono().map(|m| m.silencio)).await.ok().flatten()
}

/// Un volumen que leímos como texto ("45", "missing value"…).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn leer_volumen(texto: &str) -> Option<u8> {
    texto.trim().parse::<f64>().ok().map(|v| v.clamp(0.0, 100.0).round() as u8)
}

// ── Mac ─────────────────────────────────────────────────────────

#[cfg(target_os = "macos")]
mod sistema {
    use std::{collections::HashMap, sync::Mutex};

    use super::{leer_volumen, Canal};
    use crate::{
        musica::{abierta, osascript},
        navegador,
    };

    /// Volumen que tenía cada canal antes de silenciarlo (macOS y estas apps no tienen «silencio» propio).
    static ANTES: Mutex<Option<HashMap<String, u8>>> = Mutex::new(None);

    fn recordar(id: &str, volumen: u8) {
        ANTES.lock().unwrap().get_or_insert_with(HashMap::new).insert(id.into(), volumen);
    }
    fn recordado(id: &str) -> Option<u8> {
        ANTES.lock().unwrap().as_mut().and_then(|m| m.remove(id))
    }

    pub fn silenciado_por_sylvie() -> bool {
        ANTES.lock().unwrap().as_ref().is_some_and(|m| m.contains_key("mic"))
    }

    /// Apps con volumen propio por AppleScript: (id, nombre visible, nombre de la app y del proceso).
    const APPS: [(&str, &str, &str); 2] = [("app:spotify", "Spotify", "Spotify"), ("app:musica", "Música", "Music")];

    pub fn canales() -> Vec<Canal> {
        let mut lista = Vec::new();
        let texto = osascript(
            "set v to get volume settings\n\
             return ((output volume of v) as text) & \"|\" & ((output muted of v) as text) & \"|\" & ((input volume of v) as text)",
        )
        .unwrap_or_default();
        let p: Vec<&str> = texto.split('|').collect();
        if let Some(v) = p.first().and_then(|t| leer_volumen(t)) {
            let silencio = p.get(1).is_some_and(|t| t.trim() == "true");
            lista.push(Canal { id: "salida".into(), nombre: "General".into(), volumen: v, silencio });
        }
        if let Some(v) = p.get(2).and_then(|t| leer_volumen(t)) {
            lista.push(Canal { id: "mic".into(), nombre: "Micrófono".into(), volumen: v, silencio: v == 0 });
        }
        for (id, nombre, app) in APPS {
            if !abierta(app) {
                continue;
            }
            if let Some(v) = osascript(&format!("tell application \"{app}\" to get sound volume")).and_then(|t| leer_volumen(&t)) {
                lista.push(Canal { id: id.into(), nombre: nombre.into(), volumen: v, silencio: v == 0 });
            }
        }
        if let Some((v, silencio)) = navegador::volumen() {
            lista.push(Canal { id: "app:youtube".into(), nombre: "YouTube".into(), volumen: v, silencio });
        }
        lista
    }

    pub fn volumen(id: &str, v: u8) -> Result<(), String> {
        let ok = match id {
            "salida" => osascript(&format!("set volume output volume {v}")).is_some(),
            "mic" => osascript(&format!("set volume input volume {v}")).is_some(),
            "app:youtube" => navegador::fijar_volumen(v, false).is_ok(),
            _ => {
                let (_, _, app) = APPS.iter().find(|a| a.0 == id).ok_or("No conozco esa app.")?;
                osascript(&format!("tell application \"{app}\" to set sound volume to {v}")).is_some()
            }
        };
        if v > 0 {
            recordado(id);
        }
        ok.then_some(()).ok_or_else(|| "No pude cambiar ese volumen.".into())
    }

    pub fn silenciar(id: &str, silencio: bool) -> Result<(), String> {
        match id {
            "salida" => osascript(&format!("set volume output muted {silencio}")).map(|_| ()).ok_or_else(|| "No pude silenciar el sonido.".into()),
            "app:youtube" => {
                let v = navegador::volumen().map(|(v, _)| v).unwrap_or(100);
                navegador::fijar_volumen(v, silencio)
            }
            _ if silencio => {
                let actual = canales().into_iter().find(|c| c.id == id).map(|c| c.volumen).ok_or("Este dispositivo no deja cambiar su volumen.")?;
                if actual > 0 {
                    volumen(id, 0)?;
                    recordar(id, actual);
                }
                Ok(())
            }
            _ => {
                let antes = recordado(id).filter(|v| *v > 0).unwrap_or(75);
                volumen(id, antes)
            }
        }
    }
}

// ── Windows ─────────────────────────────────────────────────────

#[cfg(windows)]
mod sistema {
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicBool, Ordering},
    };

    use windows::{
        core::Interface,
        Win32::{
            Media::Audio::{
                eCapture, eConsole, eRender, Endpoints::IAudioEndpointVolume, IAudioSessionControl2, IAudioSessionManager2,
                IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
            },
            System::Com::CLSCTX_ALL,
        },
    };

    use super::Canal;
    use crate::audio_windows::{iniciar_com, nombre_proceso, nombre_visible};

    static MIC_SILENCIADO: AtomicBool = AtomicBool::new(false);

    pub fn silenciado_por_sylvie() -> bool {
        MIC_SILENCIADO.load(Ordering::Relaxed)
    }

    fn enumerador() -> windows::core::Result<IMMDeviceEnumerator> {
        iniciar_com();
        unsafe { windows::Win32::System::Com::CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
    }

    /// Volumen general de los parlantes (o del micrófono).
    fn general(mic: bool) -> windows::core::Result<IAudioEndpointVolume> {
        unsafe {
            let dispositivo = enumerador()?.GetDefaultAudioEndpoint(if mic { eCapture } else { eRender }, eConsole)?;
            dispositivo.Activate(CLSCTX_ALL, None)
        }
    }

    /// Cada app que suena, con el control de su volumen. Una app puede tener varias sesiones.
    fn sesiones() -> windows::core::Result<Vec<(String, ISimpleAudioVolume)>> {
        let mut lista = Vec::new();
        unsafe {
            let dispositivo = enumerador()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let gestor: IAudioSessionManager2 = dispositivo.Activate(CLSCTX_ALL, None)?;
            let todas = gestor.GetSessionEnumerator()?;
            for i in 0..todas.GetCount()? {
                let Ok(control) = todas.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                let pid = control.GetProcessId().unwrap_or(0);
                if pid == 0 || pid == std::process::id() {
                    continue; // sonidos de Windows y la propia Sylvie
                }
                let Some(proceso) = nombre_proceso(pid) else { continue };
                if let Ok(volumen) = control.cast::<ISimpleAudioVolume>() {
                    lista.push((proceso, volumen));
                }
            }
        }
        Ok(lista)
    }

    fn a_porciento(v: f32) -> u8 {
        (v.clamp(0.0, 1.0) * 100.0).round() as u8
    }

    pub fn canales() -> Vec<Canal> {
        let mut lista = Vec::new();
        for (mic, id, nombre) in [(false, "salida", "General"), (true, "mic", "Micrófono")] {
            if let Ok(v) = general(mic) {
                unsafe {
                    if let Ok(nivel) = v.GetMasterVolumeLevelScalar() {
                        let silencio = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        lista.push(Canal { id: id.into(), nombre: nombre.into(), volumen: a_porciento(nivel), silencio });
                    }
                }
            }
        }
        let mut apps: BTreeMap<String, Canal> = BTreeMap::new();
        for (proceso, volumen) in sesiones().unwrap_or_default() {
            unsafe {
                let Ok(nivel) = volumen.GetMasterVolume() else { continue };
                let silencio = volumen.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                apps.entry(proceso.clone()).or_insert_with(|| Canal {
                    id: format!("app:{proceso}"),
                    nombre: nombre_visible(&proceso),
                    volumen: a_porciento(nivel),
                    silencio,
                });
            }
        }
        lista.extend(apps.into_values());
        lista
    }

    /// Aplica un cambio al canal: al dispositivo o a todas las sesiones de esa app.
    fn aplicar(
        id: &str,
        en_general: impl Fn(&IAudioEndpointVolume) -> windows::core::Result<()>,
        en_app: impl Fn(&ISimpleAudioVolume) -> windows::core::Result<()>,
    ) -> Result<(), String> {
        let error = |_| "No pude cambiar ese volumen.".to_string();
        match id {
            "salida" | "mic" => en_general(&general(id == "mic").map_err(error)?).map_err(error),
            _ => {
                let proceso = id.strip_prefix("app:").ok_or("No conozco esa app.")?;
                let mut alguna = false;
                for (p, v) in sesiones().map_err(error)? {
                    if p == proceso {
                        en_app(&v).map_err(error)?;
                        alguna = true;
                    }
                }
                alguna.then_some(()).ok_or_else(|| "Esa app ya no está sonando.".into())
            }
        }
    }

    pub fn volumen(id: &str, v: u8) -> Result<(), String> {
        let nivel = f32::from(v) / 100.0;
        unsafe {
            aplicar(
                id,
                |g| {
                    if v > 0 {
                        g.SetMute(false, std::ptr::null())?;
                    }
                    g.SetMasterVolumeLevelScalar(nivel, std::ptr::null())
                },
                |a| a.SetMasterVolume(nivel, std::ptr::null()),
            )
        }?;
        if id == "mic" && v > 0 {
            MIC_SILENCIADO.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn silenciar(id: &str, silencio: bool) -> Result<(), String> {
        unsafe {
            aplicar(id, |g| g.SetMute(silencio, std::ptr::null()), |a| a.SetMute(silencio, std::ptr::null()))
        }?;
        if id == "mic" {
            MIC_SILENCIADO.store(silencio, Ordering::Relaxed);
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod sistema {
    use super::Canal;
    pub fn canales() -> Vec<Canal> {
        Vec::new()
    }
    pub fn silenciado_por_sylvie() -> bool {
        false
    }
    pub fn volumen(_: &str, _: u8) -> Result<(), String> {
        Err("Solo en Mac y Windows.".into())
    }
    pub fn silenciar(_: &str, _: bool) -> Result<(), String> {
        Err("Solo en Mac y Windows.".into())
    }
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn lee_volumenes() {
        assert_eq!(super::leer_volumen("45\n"), Some(45));
        assert_eq!(super::leer_volumen("missing value"), None);
        assert_eq!(super::leer_volumen("130"), Some(100));
    }
}
