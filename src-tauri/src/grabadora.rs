//! Grabar voz, grabar la pantalla y tomar capturas.
//!
//! - Voz (Mac y Windows): se graba el micrófono predeterminado. En Mac queda en .m4a; en Windows, en .wav.
//! - Capturas: Mac usa la herramienta oficial `screencapture`; Windows, la Herramienta Recortes.
//! - Pantalla: Mac usa `screencapture -v` (con micrófono si quieres). En Windows se abre la grabación
//!   de la Herramienta Recortes, que se maneja desde su propia ventana.
//!
//! Todo se guarda en tu compu (Imágenes/Sylvie, Videos/Sylvie y Música/Sylvie). Nada se sube a ningún lado.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Serialize)]
pub struct Grabacion {
    /// "voz" o "pantalla"
    tipo: &'static str,
    /// Milisegundos grabados hasta ahora.
    lleva: u64,
    pausada: bool,
}

#[derive(Clone, Serialize)]
struct Lista {
    /// "voz", "pantalla" o "captura"
    tipo: &'static str,
    ruta: String,
}

struct Voz {
    parar: mpsc::Sender<()>,
    pausada: Arc<AtomicBool>,
    /// Milisegundos grabados (sin contar las pausas).
    ms: Arc<AtomicU64>,
    hilo: thread::JoinHandle<Result<PathBuf, String>>,
}

enum EnCurso {
    Voz(Voz),
    #[cfg(target_os = "macos")]
    Pantalla { proceso: std::process::Child, ruta: PathBuf, desde: Instant },
}

static ACTUAL: Mutex<Option<EnCurso>> = Mutex::new(None);

/// ¿Sylvie está usando el micrófono? (para no confundirlo con una llamada)
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn grabando() -> bool {
    ACTUAL.lock().unwrap().is_some()
}

fn estado(g: &EnCurso) -> Grabacion {
    match g {
        EnCurso::Voz(v) => Grabacion { tipo: "voz", lleva: v.ms.load(Ordering::Relaxed), pausada: v.pausada.load(Ordering::Relaxed) },
        #[cfg(target_os = "macos")]
        EnCurso::Pantalla { desde, .. } => Grabacion { tipo: "pantalla", lleva: desde.elapsed().as_millis() as u64, pausada: false },
    }
}

/// Carpeta "Sylvie" dentro de Imágenes, Videos o Música, y un nombre con la fecha.
fn archivo_nuevo(app: &AppHandle, tipo: &str, extension: &str) -> Result<PathBuf, String> {
    let (base, nombre) = match tipo {
        "voz" => (app.path().audio_dir(), "Voz"),
        "pantalla" => (app.path().video_dir(), "Pantalla"),
        _ => (app.path().picture_dir(), "Captura"),
    };
    let carpeta = base.map_err(|e| format!("No encontré la carpeta para guardar: {e}"))?.join("Sylvie");
    fs::create_dir_all(&carpeta).map_err(|e| format!("No pude crear la carpeta Sylvie: {e}"))?;
    let fecha = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
    Ok(carpeta.join(format!("{nombre} {fecha}.{extension}")))
}

fn avisar_lista(app: &AppHandle, tipo: &'static str, ruta: &Path) {
    let _ = app.emit("captura-lista", Lista { tipo, ruta: ruta.to_string_lossy().into_owned() });
}

/// Grabación en curso (o null).
#[tauri::command]
pub fn grabacion_actual() -> Option<Grabacion> {
    ACTUAL.lock().unwrap().as_ref().map(estado)
}

// ── Voz ─────────────────────────────────────────────────────────

type Escritor = Arc<Mutex<Option<hound::WavWriter<std::io::BufWriter<fs::File>>>>>;

/// Lo que comparten el micrófono y el hilo que avisa.
struct Medidor {
    escritor: Escritor,
    pausada: Arc<AtomicBool>,
    ms: Arc<AtomicU64>,
    /// Volumen más alto desde el último aviso (0 a 1000).
    pico: Arc<AtomicU64>,
    canales: usize,
    frecuencia: u64,
    muestras: u64,
}

impl Medidor {
    /// Recibe lo que oye el micrófono, lo pasa a mono y lo escribe.
    fn recibir<T: Copy>(&mut self, datos: &[T], a_f32: impl Fn(T) -> f32) {
        if self.pausada.load(Ordering::Relaxed) {
            return;
        }
        let mut pico = 0f32;
        if let Ok(mut e) = self.escritor.lock() {
            let Some(e) = e.as_mut() else { return };
            for cuadro in datos.chunks(self.canales.max(1)) {
                let v = cuadro.iter().map(|x| a_f32(*x)).sum::<f32>() / cuadro.len() as f32;
                pico = pico.max(v.abs());
                let _ = e.write_sample((v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
                self.muestras += 1;
            }
        }
        self.ms.store(self.muestras * 1000 / self.frecuencia.max(1), Ordering::Relaxed);
        self.pico.fetch_max((pico * 1000.0) as u64, Ordering::Relaxed);
    }
}

/// Graba hasta que llegue la señal de parar. Corre en su propio hilo (el micrófono no se puede mover entre hilos).
fn grabar_voz(
    app: AppHandle,
    wav: PathBuf,
    pausada: Arc<AtomicBool>,
    ms: Arc<AtomicU64>,
    parar: mpsc::Receiver<()>,
    listo: mpsc::Sender<Result<(), String>>,
) -> Result<PathBuf, String> {
    let pico = Arc::new(AtomicU64::new(0));
    let escritor: Escritor = Arc::new(Mutex::new(None));
    let armar = || -> Result<cpal::Stream, String> {
        let mic = cpal::default_host().default_input_device().ok_or("No encontré ningún micrófono.")?;
        let formato = mic.default_input_config().map_err(|e| format!("No pude usar el micrófono: {e}"))?;
        let (canales, frecuencia) = (formato.channels() as usize, formato.sample_rate());
        let spec = hound::WavSpec { channels: 1, sample_rate: frecuencia, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        *escritor.lock().unwrap() = Some(hound::WavWriter::create(&wav, spec).map_err(|e| format!("No pude crear el archivo: {e}"))?);
        let mut m = Medidor {
            escritor: escritor.clone(),
            pausada: pausada.clone(),
            ms: ms.clone(),
            pico: pico.clone(),
            canales,
            frecuencia: u64::from(frecuencia),
            muestras: 0,
        };
        let config: cpal::StreamConfig = formato.config();
        let fallo = |e| eprintln!("Micrófono: {e}");
        let flujo = match formato.sample_format() {
            cpal::SampleFormat::F32 => mic.build_input_stream(config, move |d: &[f32], _: &_| m.recibir(d, |x| x), fallo, None),
            cpal::SampleFormat::I16 => mic.build_input_stream(config, move |d: &[i16], _: &_| m.recibir(d, |x| f32::from(x) / 32768.0), fallo, None),
            cpal::SampleFormat::I32 => {
                mic.build_input_stream(config, move |d: &[i32], _: &_| m.recibir(d, |x| x as f32 / 2_147_483_648.0), fallo, None)
            }
            otro => return Err(format!("Este micrófono usa un formato que no conozco ({otro}).")),
        }
        .map_err(|e| format!("No pude abrir el micrófono: {e}"))?;
        flujo.play().map_err(|e| format!("No pude encender el micrófono: {e}"))?;
        Ok(flujo)
    };
    let flujo = match armar() {
        Ok(f) => {
            let _ = listo.send(Ok(()));
            f
        }
        Err(e) => {
            let _ = listo.send(Err(e.clone()));
            let _ = fs::remove_file(&wav);
            return Err(e);
        }
    };
    // Unas 14 veces por segundo le cuenta a la interfaz qué tan fuerte suena (para la enredadera).
    let empezo = Instant::now();
    let (mut oyo_algo, mut aviso_mudo) = (false, false);
    while let Err(mpsc::RecvTimeoutError::Timeout) = parar.recv_timeout(Duration::from_millis(70)) {
        let nivel = pico.swap(0, Ordering::Relaxed);
        oyo_algo |= nivel > 0;
        let _ = app.emit("nivel-voz", (nivel, ms.load(Ordering::Relaxed)));
        if !oyo_algo && !aviso_mudo && empezo.elapsed() > Duration::from_secs(4) && !pausada.load(Ordering::Relaxed) {
            aviso_mudo = true;
            let _ = app.emit("voz-muda", ());
        }
    }
    drop(flujo);
    let terminado = escritor.lock().unwrap().take();
    if let Some(e) = terminado {
        e.finalize().map_err(|e| format!("No pude terminar el archivo: {e}"))?;
    }
    Ok(comprimir(wav))
}

/// Mac: pasa el WAV a M4A con la herramienta del sistema (pesa unas 8 veces menos). Si falla, queda el WAV.
fn comprimir(wav: PathBuf) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let m4a = wav.with_extension("m4a");
        let ok = std::process::Command::new("afconvert")
            .args(["-f", "m4af", "-d", "aac", "-b", "96000"])
            .arg(&wav)
            .arg(&m4a)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && m4a.exists() {
            let _ = fs::remove_file(&wav);
            return m4a;
        }
    }
    wav
}

#[tauri::command]
pub async fn grabar_voz_iniciar(app: AppHandle) -> Result<Grabacion, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut actual = ACTUAL.lock().unwrap();
        if actual.is_some() {
            return Err("Ya hay una grabación en curso.".into());
        }
        let wav = archivo_nuevo(&app, "voz", "wav")?;
        let (parar, senal) = mpsc::channel();
        let (listo, respuesta) = mpsc::channel();
        let (pausada, ms) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        let hilo = {
            let (app, pausada, ms) = (app.clone(), pausada.clone(), ms.clone());
            thread::spawn(move || grabar_voz(app, wav, pausada, ms, senal, listo))
        };
        respuesta.recv_timeout(Duration::from_secs(10)).map_err(|_| "El micrófono no respondió.".to_string())??;
        let g = EnCurso::Voz(Voz { parar, pausada, ms, hilo });
        let e = estado(&g);
        *actual = Some(g);
        Ok(e)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Pausa o sigue la grabación de voz.
#[tauri::command]
pub fn grabar_pausar(pausar: bool) -> Result<(), String> {
    match ACTUAL.lock().unwrap().as_ref() {
        Some(EnCurso::Voz(v)) => {
            v.pausada.store(pausar, Ordering::Relaxed);
            Ok(())
        }
        _ => Err("Solo se puede pausar la grabación de voz.".into()),
    }
}

fn terminar(g: EnCurso) -> Result<(&'static str, PathBuf), String> {
    match g {
        EnCurso::Voz(v) => {
            let _ = v.parar.send(());
            Ok(("voz", v.hilo.join().map_err(|_| "La grabación se cortó.".to_string())??))
        }
        #[cfg(target_os = "macos")]
        EnCurso::Pantalla { mut proceso, ruta, .. } => {
            pantalla::parar(&mut proceso);
            Ok(("pantalla", ruta))
        }
    }
}

/// Al salir de Sylvie: termina y guarda lo que se estaba grabando.
pub fn al_salir() {
    let g = ACTUAL.lock().unwrap().take();
    if let Some(g) = g {
        let _ = terminar(g);
    }
}

/// Termina la grabación. Con `descartar`, borra el archivo.
#[tauri::command]
pub async fn grabar_detener(app: AppHandle, descartar: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(g) = ACTUAL.lock().unwrap().take() else { return Ok(()) };
        let (tipo, ruta) = terminar(g)?;
        if descartar {
            let _ = fs::remove_file(&ruta);
            return Ok(());
        }
        if !ruta.exists() {
            return Err("La grabación no se guardó.".into());
        }
        avisar_lista(&app, tipo, &ruta);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── Pantalla y capturas ─────────────────────────────────────────

#[cfg(target_os = "macos")]
mod pantalla {
    use std::{
        io::Write,
        process::{Child, Command},
        thread,
        time::{Duration, Instant},
    };

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }

    /// ¿macOS deja ver la pantalla? Si no, lo pide y abre los ajustes en el lugar justo.
    ///
    /// - En modo prueba, el permiso es de la app que abrió Sylvie (la Terminal), no de Sylvie.
    /// - Instalada: la firma cambia en cada versión y macOS sigue mostrando «activado» el permiso de
    ///   la anterior sin respetarlo. Por eso, la primera vez de cada versión, se borra y se pide de nuevo.
    pub fn permiso(app: &tauri::AppHandle) -> Result<(), String> {
        if unsafe { CGPreflightScreenCaptureAccess() } {
            return Ok(());
        }
        let mut primera = false;
        if !cfg!(debug_assertions) {
            if let Ok(marca) = crate::configuracion::ruta(app, "permiso-pantalla.txt") {
                let version = app.package_info().version.to_string();
                if std::fs::read_to_string(&marca).unwrap_or_default() != version {
                    primera = true;
                    let _ = Command::new("tccutil").args(["reset", "ScreenCapture", &app.config().identifier]).status();
                    let _ = std::fs::write(&marca, version);
                }
            }
        }
        if unsafe { CGRequestScreenCaptureAccess() } {
            return Ok(());
        }
        if !primera {
            let _ = Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture").status();
        }
        Err(if cfg!(debug_assertions) {
            "Modo prueba: activa «Terminal» (no Sylvie) en Grabación de pantalla, ciérrala con ⌘Q y vuelve a empezar.".into()
        } else {
            "Activa «Sylvie» en Grabación de pantalla y vuelve a abrirla.".into()
        })
    }

    /// `screencapture -v` termina bien cuando recibe una tecla o Ctrl+C: probamos las dos.
    pub fn parar(proceso: &mut Child) {
        let espera = |p: &mut Child, segundos: u64| {
            let desde = Instant::now();
            while desde.elapsed() < Duration::from_secs(segundos) {
                if !matches!(p.try_wait(), Ok(None)) {
                    return true;
                }
                thread::sleep(Duration::from_millis(100));
            }
            false
        };
        if let Some(entrada) = proceso.stdin.as_mut() {
            let _ = entrada.write_all(b"\n");
            let _ = entrada.flush();
        }
        if espera(proceso, 2) {
            return;
        }
        let _ = Command::new("kill").args(["-INT", &proceso.id().to_string()]).status();
        if !espera(proceso, 20) {
            let _ = proceso.kill();
            let _ = proceso.wait();
        }
    }
}

/// Graba toda la pantalla. En Windows abre la grabación de la Herramienta Recortes y devuelve null.
#[tauri::command]
pub async fn grabar_pantalla_iniciar(app: AppHandle, con_microfono: bool) -> Result<Option<Grabacion>, String> {
    tauri::async_runtime::spawn_blocking(move || iniciar_pantalla(app, con_microfono)).await.map_err(|e| e.to_string())?
}

#[cfg(target_os = "macos")]
fn iniciar_pantalla(app: AppHandle, con_microfono: bool) -> Result<Option<Grabacion>, String> {
    use std::process::{Command, Stdio};
    let mut actual = ACTUAL.lock().unwrap();
    if actual.is_some() {
        return Err("Ya hay una grabación en curso.".into());
    }
    pantalla::permiso(&app)?;
    let ruta = archivo_nuevo(&app, "pantalla", "mov")?;
    let mut comando = Command::new("screencapture");
    comando.arg("-v");
    if con_microfono {
        comando.arg("-g");
    }
    let mut proceso = comando
        .arg(&ruta)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("No pude empezar a grabar: {e}"))?;
    thread::sleep(Duration::from_millis(700));
    if !matches!(proceso.try_wait(), Ok(None)) {
        return Err("macOS no dejó empezar la grabación. Revisa el permiso de Grabación de pantalla.".into());
    }
    let g = EnCurso::Pantalla { proceso, ruta, desde: Instant::now() };
    let e = estado(&g);
    *actual = Some(g);
    drop(actual);
    // Si la grabación se corta por su cuenta (disco lleno, la paraste desde macOS…), avisar igual.
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(1));
        let mut actual = ACTUAL.lock().unwrap();
        let Some(EnCurso::Pantalla { proceso, ruta, .. }) = actual.as_mut() else { return };
        if matches!(proceso.try_wait(), Ok(None)) {
            continue;
        }
        let ruta = ruta.clone();
        *actual = None;
        drop(actual);
        let _ = app.emit("grabacion-cortada", ());
        if ruta.exists() {
            avisar_lista(&app, "pantalla", &ruta);
        }
        return;
    });
    Ok(Some(e))
}

#[cfg(windows)]
fn iniciar_pantalla(_app: AppHandle, _con_microfono: bool) -> Result<Option<Grabacion>, String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN, VK_R, VK_SHIFT,
    };
    // Windows + Mayús + R: el atajo oficial para grabar la pantalla (Windows 11).
    let tecla = |k: VIRTUAL_KEY, soltar: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: k, dwFlags: if soltar { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() },
        },
    };
    let teclas = [
        tecla(VK_LWIN, false),
        tecla(VK_SHIFT, false),
        tecla(VK_R, false),
        tecla(VK_R, true),
        tecla(VK_SHIFT, true),
        tecla(VK_LWIN, true),
    ];
    let enviadas = unsafe { SendInput(&teclas, std::mem::size_of::<INPUT>() as i32) };
    if enviadas as usize == teclas.len() {
        Ok(None)
    } else {
        Err("Windows no dejó abrir la grabación. Prueba con Windows + Mayús + R.".into())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn iniciar_pantalla(_app: AppHandle, _con_microfono: bool) -> Result<Option<Grabacion>, String> {
    Err("Solo en Mac y Windows.".into())
}

/// Toma una captura. `modo`: "area", "ventana" o "pantalla". Devuelve false si la cancelaste.
#[tauri::command]
pub async fn capturar(app: AppHandle, modo: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        thread::sleep(Duration::from_millis(450)); // deja que el panel de Sylvie termine de cerrarse
        let ruta = archivo_nuevo(&app, "captura", "png")?;
        let tomada = tomar_captura(&app, &modo, &ruta)?;
        if tomada {
            avisar_lista(&app, "captura", &ruta);
        }
        Ok(tomada)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(target_os = "macos")]
fn tomar_captura(app: &AppHandle, modo: &str, ruta: &Path) -> Result<bool, String> {
    pantalla::permiso(app)?;
    let mut comando = std::process::Command::new("screencapture");
    match modo {
        "area" => comando.arg("-i"),
        "ventana" => comando.args(["-i", "-w"]),
        _ => &mut comando,
    };
    comando.arg(ruta).status().map_err(|e| format!("No pude tomar la captura: {e}"))?;
    if !ruta.exists() {
        return Ok(false); // Esc = cancelada
    }
    // Además queda lista para pegar.
    let texto = ruta.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let _ = crate::musica::osascript(&format!("set the clipboard to (read (POSIX file \"{texto}\") as «class PNGf»)"));
    Ok(true)
}

/// Windows: abre Recortes, espera a que la captura llegue al portapapeles y la guarda.
#[cfg(windows)]
fn tomar_captura(_app: &AppHandle, _modo: &str, ruta: &Path) -> Result<bool, String> {
    let antes = crate::portapapeles::contador();
    std::process::Command::new("explorer.exe")
        .arg("ms-screenclip:")
        .spawn()
        .map_err(|e| format!("No pude abrir Recortes: {e}"))?;
    let desde = Instant::now();
    while desde.elapsed() < Duration::from_secs(90) {
        thread::sleep(Duration::from_millis(300));
        if crate::portapapeles::contador() == antes {
            continue;
        }
        if let Some(png) = crate::portapapeles::imagen_png() {
            fs::write(ruta, png).map_err(|e| format!("No pude guardar la captura: {e}"))?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn tomar_captura(_app: &AppHandle, _modo: &str, _ruta: &Path) -> Result<bool, String> {
    Err("Solo en Mac y Windows.".into())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_voz_queda_en_mono_y_respeta_la_pausa() {
        let ruta = std::env::temp_dir().join("sylvie-prueba.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let escritor: Escritor = Arc::new(Mutex::new(Some(hound::WavWriter::create(&ruta, spec).unwrap())));
        let mut m = Medidor {
            escritor: escritor.clone(),
            pausada: Arc::new(AtomicBool::new(false)),
            ms: Arc::new(AtomicU64::new(0)),
            pico: Arc::new(AtomicU64::new(0)),
            canales: 2,
            frecuencia: 48_000,
            muestras: 0,
        };
        let medio_segundo: Vec<f32> = (0..24_000).flat_map(|_| [0.5, 0.3]).collect();
        m.recibir(&medio_segundo, |x| x);
        m.pausada.store(true, Ordering::Relaxed);
        m.recibir(&medio_segundo, |x| x);
        m.pausada.store(false, Ordering::Relaxed);
        m.recibir(&medio_segundo, |x| x);
        assert_eq!(m.ms.load(Ordering::Relaxed), 1000);
        assert_eq!(m.pico.load(Ordering::Relaxed), 400);
        escritor.lock().unwrap().take().unwrap().finalize().unwrap();
        let mut l = hound::WavReader::open(&ruta).unwrap();
        assert_eq!(l.duration(), 48_000);
        assert_eq!(l.samples::<i16>().next().unwrap().unwrap(), (0.4 * 32767.0) as i16);
        let _ = fs::remove_file(ruta);
    }
}
