//! Historial del portapapeles: lo último que copiaste, para volver a copiarlo con un clic.
//!
//! Privacidad:
//! - Está APAGADO hasta que lo actives desde el notch.
//! - Vive solo en la memoria: no se escribe en ningún archivo y se borra al cerrar Sylvie.
//! - No guarda lo que los gestores de contraseñas marcan como confidencial.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::configuracion;

const MAX_ELEMENTOS: usize = 40;
const MAX_IMAGENES: usize = 8;
const MAX_TEXTO: usize = 200_000;
const MAX_PIXELES: usize = 24_000_000;
const ANCHO_MINIATURA: usize = 120;

#[derive(Clone, PartialEq)]
enum Contenido {
    Texto(String),
    Imagen(Vec<u8>), // PNG
    Archivos(Vec<PathBuf>),
}

struct Elemento {
    id: u64,
    contenido: Contenido,
    detalle: String,
    miniatura: Option<String>,
    cuando: u64,
    fijo: bool,
}

/// Lo que ve la interfaz (nunca el texto completo).
#[derive(Serialize)]
pub struct Vista {
    id: u64,
    /// "texto", "enlace", "imagen" o "archivos"
    tipo: &'static str,
    vista: String,
    detalle: String,
    miniatura: Option<String>,
    cuando: u64,
    fijo: bool,
}

#[derive(Serialize)]
pub struct Portapapeles {
    activo: bool,
    elementos: Vec<Vista>,
}

static ACTIVO: AtomicBool = AtomicBool::new(false);
static SIGUIENTE: AtomicU64 = AtomicU64::new(1);
/// Último cambio del portapapeles que ya vimos (o que hizo la propia Sylvie).
static VISTO: AtomicI64 = AtomicI64::new(-1);
static HISTORIAL: Mutex<Vec<Elemento>> = Mutex::new(Vec::new());

fn es_enlace(t: &str) -> bool {
    let t = t.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && !t.contains(char::is_whitespace)
}

fn tipo(c: &Contenido) -> &'static str {
    match c {
        Contenido::Texto(t) if es_enlace(t) => "enlace",
        Contenido::Texto(_) => "texto",
        Contenido::Imagen(_) => "imagen",
        Contenido::Archivos(_) => "archivos",
    }
}

fn nombre(ruta: &PathBuf) -> String {
    ruta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn resumen(c: &Contenido) -> String {
    match c {
        Contenido::Texto(t) => t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect(),
        Contenido::Imagen(_) => "Imagen".into(),
        Contenido::Archivos(r) if r.len() == 1 => nombre(&r[0]),
        Contenido::Archivos(r) => format!("{} archivos: {}", r.len(), r.iter().take(3).map(nombre).collect::<Vec<_>>().join(", ")),
    }
}

/// Agrega algo al principio. Si ya estaba, sube al primer lugar (y conserva el alfiler).
fn agregar(lista: &mut Vec<Elemento>, contenido: Contenido, detalle: String, miniatura: Option<String>, cuando: u64) {
    if let Some(i) = lista.iter().position(|e| e.contenido == contenido) {
        let mut e = lista.remove(i);
        e.cuando = cuando;
        lista.insert(0, e);
        return;
    }
    let id = SIGUIENTE.fetch_add(1, Ordering::Relaxed);
    lista.insert(0, Elemento { id, contenido, detalle, miniatura, cuando, fijo: false });
    // Se van los más viejos que no estén fijados.
    let mut imagenes = 0;
    lista.retain(|e| {
        if matches!(e.contenido, Contenido::Imagen(_)) {
            imagenes += 1;
            return e.fijo || imagenes <= MAX_IMAGENES;
        }
        true
    });
    while lista.len() > MAX_ELEMENTOS {
        let Some(i) = lista.iter().rposition(|e| !e.fijo) else { break };
        lista.remove(i);
    }
}

// ── Imágenes ────────────────────────────────────────────────────

fn a_png(ancho: usize, alto: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut salida = Vec::new();
    let mut c = png::Encoder::new(&mut salida, ancho as u32, alto as u32);
    c.set_color(png::ColorType::Rgba);
    c.set_depth(png::BitDepth::Eight);
    c.set_compression(png::Compression::Fast);
    let mut e = c.write_header().ok()?;
    e.write_image_data(rgba).ok()?;
    e.finish().ok()?;
    Some(salida)
}

/// PNG → (ancho, alto, RGBA). Solo lee los que escribió `a_png`.
fn de_png(png: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut l = png::Decoder::new(std::io::Cursor::new(png)).read_info().ok()?;
    let mut datos = vec![0; l.output_buffer_size()?];
    let info = l.next_frame(&mut datos).ok()?;
    datos.truncate(info.buffer_size());
    Some((info.width as usize, info.height as usize, datos))
}

/// Versión chiquita para la lista (promedia cada bloque de puntos).
fn miniatura(ancho: usize, alto: usize, rgba: &[u8]) -> Option<String> {
    let paso = ancho.max(alto).div_ceil(ANCHO_MINIATURA).max(1);
    let (w, h) = ((ancho / paso).max(1), (alto / paso).max(1));
    let mut chica = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (mut suma, mut n) = ([0u32; 4], 0u32);
            for dy in (0..paso).step_by((paso / 4).max(1)) {
                for dx in (0..paso).step_by((paso / 4).max(1)) {
                    let i = ((y * paso + dy).min(alto - 1) * ancho + (x * paso + dx).min(ancho - 1)) * 4;
                    let p = rgba.get(i..i + 4)?;
                    (0..4).for_each(|k| suma[k] += u32::from(p[k]));
                    n += 1;
                }
            }
            chica.extend(suma.iter().map(|s| (s / n) as u8));
        }
    }
    let png = a_png(w, h, &chica)?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

/// La imagen que hay ahora en el portapapeles, como PNG.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn imagen_png() -> Option<Vec<u8>> {
    let i = arboard::Clipboard::new().ok()?.get_image().ok()?;
    a_png(i.width, i.height, &i.bytes)
}

// ── Lo que cada sistema sabe del portapapeles ───────────────────

/// Número que cambia cada vez que se copia algo (así no hay que leer el contenido a cada rato).
#[cfg(target_os = "macos")]
pub fn contador() -> i64 {
    use objc2::{class, msg_send, rc::autoreleasepool, runtime::AnyObject};
    autoreleasepool(|_| unsafe {
        let p: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let n: isize = msg_send![p, changeCount];
        n as i64
    })
}

/// ¿Lo copiado viene marcado como confidencial o pasajero? (así lo marcan los gestores de contraseñas)
#[cfg(target_os = "macos")]
fn confidencial() -> bool {
    use objc2::{class, msg_send, rc::autoreleasepool, runtime::AnyObject};
    const MARCAS: [&std::ffi::CStr; 3] =
        [c"org.nspasteboard.ConcealedType", c"org.nspasteboard.TransientType", c"com.agilebits.onepassword"];
    autoreleasepool(|_| unsafe {
        let p: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let tipos: *mut AnyObject = msg_send![p, types];
        if tipos.is_null() {
            return false;
        }
        MARCAS.iter().any(|m| {
            let t: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: m.as_ptr()];
            let si: bool = msg_send![tipos, containsObject: t];
            si
        })
    })
}

#[cfg(windows)]
pub fn contador() -> i64 {
    i64::from(unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() })
}

#[cfg(windows)]
fn confidencial() -> bool {
    use windows::{
        core::w,
        Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW},
    };
    [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")]
        .into_iter()
        .any(|m| unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(m)) }.is_ok())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn contador() -> i64 {
    0
}

#[cfg(not(any(target_os = "macos", windows)))]
fn confidencial() -> bool {
    false
}

// ── Vigilante ───────────────────────────────────────────────────

fn leer() -> Option<(Contenido, String, Option<String>)> {
    let mut p = arboard::Clipboard::new().ok()?;
    if let Ok(rutas) = p.get().file_list() {
        if !rutas.is_empty() {
            return Some((Contenido::Archivos(rutas), String::new(), None));
        }
    }
    if let Ok(t) = p.get_text() {
        if !t.trim().is_empty() {
            return (t.len() <= MAX_TEXTO).then(|| {
                let detalle = if t.chars().count() > 160 { format!("{} letras", t.chars().count()) } else { String::new() };
                (Contenido::Texto(t), detalle, None)
            });
        }
    }
    let i = p.get_image().ok()?;
    if i.width * i.height > MAX_PIXELES || i.width == 0 || i.height == 0 {
        return None;
    }
    let mini = miniatura(i.width, i.height, &i.bytes);
    Some((Contenido::Imagen(a_png(i.width, i.height, &i.bytes)?), format!("{} × {}", i.width, i.height), mini))
}

pub fn iniciar(app: AppHandle) {
    ACTIVO.store(configuracion::leer(&app).portapapeles, Ordering::Relaxed);
    VISTO.store(contador(), Ordering::Relaxed);
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(700));
        if !ACTIVO.load(Ordering::Relaxed) {
            continue;
        }
        let n = contador();
        if VISTO.swap(n, Ordering::Relaxed) == n || confidencial() {
            continue;
        }
        let Some((contenido, detalle, mini)) = leer() else { continue };
        let ahora = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        agregar(&mut HISTORIAL.lock().unwrap(), contenido, detalle, mini, ahora);
        let _ = app.emit("portapapeles", ());
    });
}

// ── Comandos ────────────────────────────────────────────────────

#[tauri::command]
pub fn portapapeles_lista() -> Portapapeles {
    let lista = HISTORIAL.lock().unwrap();
    // Primero los fijados.
    let mut orden: Vec<&Elemento> = lista.iter().collect();
    orden.sort_by_key(|e| !e.fijo);
    let elementos = orden
        .into_iter()
        .map(|e| Vista {
            id: e.id,
            tipo: tipo(&e.contenido),
            vista: resumen(&e.contenido),
            detalle: e.detalle.clone(),
            miniatura: e.miniatura.clone(),
            cuando: e.cuando,
            fijo: e.fijo,
        })
        .collect();
    Portapapeles { activo: ACTIVO.load(Ordering::Relaxed), elementos }
}

/// Enciende o apaga el historial. Al apagarlo, se borra todo.
#[tauri::command]
pub fn portapapeles_activar(app: AppHandle, activo: bool) -> Result<(), String> {
    let mut ajustes = configuracion::leer(&app);
    ajustes.portapapeles = activo;
    configuracion::guardar(&app, &ajustes)?;
    VISTO.store(contador(), Ordering::Relaxed); // lo copiado antes de activarlo no se guarda
    ACTIVO.store(activo, Ordering::Relaxed);
    if !activo {
        HISTORIAL.lock().unwrap().clear();
    }
    Ok(())
}

/// Vuelve a poner un elemento en el portapapeles.
#[tauri::command]
pub async fn portapapeles_copiar(id: u64) -> Result<(), String> {
    let contenido = HISTORIAL.lock().unwrap().iter().find(|e| e.id == id).map(|e| e.contenido.clone()).ok_or("Eso ya no está en la lista.")?;
    tauri::async_runtime::spawn_blocking(move || {
        match contenido {
            Contenido::Texto(t) => poner(|p| p.set_text(t.clone())),
            Contenido::Archivos(r) => poner(|p| p.set().file_list(&r)),
            Contenido::Imagen(png) => {
                let (width, height, bytes) = de_png(&png).ok_or("No pude leer esa imagen.")?;
                poner(|p| p.set_image(arboard::ImageData { width, height, bytes: bytes.as_slice().into() }))
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Escribe en el portapapeles sin que Sylvie lo vuelva a anotar como algo nuevo.
fn poner(f: impl FnOnce(&mut arboard::Clipboard) -> Result<(), arboard::Error>) -> Result<(), String> {
    let mut p = arboard::Clipboard::new().map_err(|e| format!("No pude usar el portapapeles: {e}"))?;
    f(&mut p).map_err(|e| format!("No pude copiarlo: {e}"))?;
    VISTO.store(contador(), Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn portapapeles_fijar(id: u64) {
    if let Some(e) = HISTORIAL.lock().unwrap().iter_mut().find(|e| e.id == id) {
        e.fijo = !e.fijo;
    }
}

/// Borra un elemento; sin `id`, todos los que no estén fijados.
#[tauri::command]
pub fn portapapeles_borrar(id: Option<u64>) {
    HISTORIAL.lock().unwrap().retain(|e| match id {
        Some(id) => e.id != id,
        None => e.fijo,
    });
}

/// Copia los archivos de la bandeja, para pegarlos en WhatsApp, Discord, un correo, una carpeta…
#[tauri::command]
pub async fn copiar_archivos(rutas: Vec<String>) -> Result<(), String> {
    let rutas: Vec<PathBuf> = rutas.into_iter().map(PathBuf::from).filter(|r| r.exists()).collect();
    if rutas.is_empty() {
        return Err("Esos archivos ya no están ahí.".into());
    }
    tauri::async_runtime::spawn_blocking(move || poner(|p| p.set().file_list(&rutas))).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn texto(t: &str) -> Contenido {
        Contenido::Texto(t.into())
    }

    #[test]
    fn repetido_sube_y_conserva_el_alfiler() {
        let mut l = Vec::new();
        for t in ["a", "b", "c"] {
            agregar(&mut l, texto(t), String::new(), None, 1);
        }
        l[2].fijo = true; // "a"
        agregar(&mut l, texto("a"), String::new(), None, 2);
        assert_eq!(l.len(), 3);
        assert!(l[0].contenido == texto("a") && l[0].fijo && l[0].cuando == 2);
    }

    #[test]
    fn respeta_los_limites_y_los_fijados() {
        let mut l = Vec::new();
        agregar(&mut l, texto("fijo"), String::new(), None, 0);
        l[0].fijo = true;
        for i in 0..100 {
            agregar(&mut l, texto(&i.to_string()), String::new(), None, i);
        }
        assert_eq!(l.len(), MAX_ELEMENTOS);
        assert!(l.iter().any(|e| e.contenido == texto("fijo")));
        for i in 0..20u8 {
            agregar(&mut l, Contenido::Imagen(vec![i]), String::new(), None, 0);
        }
        assert_eq!(l.iter().filter(|e| matches!(e.contenido, Contenido::Imagen(_))).count(), MAX_IMAGENES);
    }

    #[test]
    fn distingue_enlaces() {
        assert_eq!(tipo(&texto("https://meet.google.com/abc")), "enlace");
        assert_eq!(tipo(&texto("mira https://x.com")), "texto");
    }

    #[test]
    fn imagen_ida_y_vuelta() {
        let rgba: Vec<u8> = (0..300 * 200).flat_map(|i| [(i % 256) as u8, 10, 20, 255]).collect();
        let (w, h, d) = de_png(&a_png(300, 200, &rgba).unwrap()).unwrap();
        assert_eq!((w, h), (300, 200));
        assert!(d == rgba);
        assert!(miniatura(300, 200, &rgba).unwrap().starts_with("data:image/png;base64,"));
        assert!(miniatura(1, 1, &rgba[..4]).is_some());
    }
}
