//! Ayudas de Windows para el mezclador y las llamadas: qué apps usan el micrófono,
//! cómo se llaman, y sus ventanas. Solo se mira QUIÉN usa el micrófono; nunca se escucha nada.

use windows::{
    core::{Interface, BOOL, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        Media::Audio::{
            eCapture, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
            DEVICE_STATE_ACTIVE,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
        },
    },
};

pub fn iniciar_com() {
    // Si este hilo ya lo tenía iniciado (o de otro modo), no pasa nada.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// Nombre del programa en minúsculas y sin ".exe" ("discord", "chrome", "zoom").
pub fn nombre_proceso(pid: u32) -> Option<String> {
    unsafe {
        let proceso = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut texto = [0u16; 600];
        let mut largo = texto.len() as u32;
        let r = QueryFullProcessImageNameW(proceso, PROCESS_NAME_WIN32, PWSTR(texto.as_mut_ptr()), &mut largo);
        let _ = CloseHandle(proceso);
        r.ok()?;
        let ruta = String::from_utf16_lossy(&texto[..largo as usize]);
        let archivo = ruta.rsplit('\\').next()?.to_lowercase();
        Some(archivo.trim_end_matches(".exe").to_string())
    }
}

/// Nombre para mostrar: los conocidos bien escritos; el resto, con mayúscula inicial.
pub fn nombre_visible(proceso: &str) -> String {
    match proceso {
        "chrome" => "Chrome".into(),
        "msedge" | "msedgewebview2" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "brave" => "Brave".into(),
        "ms-teams" | "teams" => "Teams".into(),
        "vlc" => "VLC".into(),
        "obs64" => "OBS".into(),
        "whatsapp" | "whatsapp.root" => "WhatsApp".into(),
        otro => {
            let mut letras = otro.chars();
            letras.next().map(|c| c.to_uppercase().collect::<String>() + letras.as_str()).unwrap_or_default()
        }
    }
}

/// Programas que están usando algún micrófono ahora mismo.
pub fn usan_microfono() -> Vec<String> {
    fn buscar() -> windows::core::Result<Vec<String>> {
        let mut lista = Vec::new();
        unsafe {
            let enumerador: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dispositivos = enumerador.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            for d in 0..dispositivos.GetCount()? {
                let Ok(gestor) = dispositivos.Item(d).and_then(|x| x.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
                let Ok(sesiones) = gestor.GetSessionEnumerator() else { continue };
                for i in 0..sesiones.GetCount().unwrap_or(0) {
                    let Ok(s) = sesiones.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                    if s.GetState() != Ok(AudioSessionStateActive) {
                        continue;
                    }
                    let pid = s.GetProcessId().unwrap_or(0);
                    if pid != 0 && pid != std::process::id() {
                        lista.extend(nombre_proceso(pid));
                    }
                }
            }
        }
        Ok(lista)
    }
    iniciar_com();
    buscar().unwrap_or_default()
}

/// Primera ventana visible cuyo título cumple la condición.
pub fn ventana_con(condicion: impl Fn(&str) -> bool) -> Option<HWND> {
    unsafe extern "system" fn anotar(ventana: HWND, dato: LPARAM) -> BOOL {
        let lista = &mut *(dato.0 as *mut Vec<(HWND, String)>);
        if IsWindowVisible(ventana).as_bool() {
            let mut texto = [0u16; 400];
            let n = GetWindowTextW(ventana, &mut texto);
            if n > 0 {
                lista.push((ventana, String::from_utf16_lossy(&texto[..n as usize])));
            }
        }
        BOOL(1)
    }
    let mut lista: Vec<(HWND, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(anotar), LPARAM(&mut lista as *mut _ as isize));
    }
    lista.into_iter().find(|(_, t)| condicion(t)).map(|(v, _)| v)
}

/// Trae una ventana al frente (la restaura si estaba minimizada).
pub fn traer_al_frente(ventana: HWND) -> bool {
    unsafe {
        if IsIconic(ventana).as_bool() {
            let _ = ShowWindow(ventana, SW_RESTORE);
        }
        SetForegroundWindow(ventana).as_bool()
    }
}
