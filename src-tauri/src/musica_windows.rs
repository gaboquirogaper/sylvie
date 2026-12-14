//! Música en Windows: usa la función oficial de Windows para «lo que está sonando»
//! (los controles multimedia del sistema, los mismos del panel de volumen).
//!
//! Funciona con cualquier app que se muestre ahí: Spotify, Apple Music, YouTube y
//! YouTube Music en Chrome, Edge, Brave o Firefox, etc. Solo lee y controla
//! (reproducir/pausar, siguiente, anterior, mover); nunca abre ninguna app.

use std::time::{SystemTime, UNIX_EPOCH};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Sesion,
    GlobalSystemMediaTransportControlsSessionManager as Gestor,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as EstadoReproduccion,
};
use windows::Storage::Streams::DataReader;

use crate::musica::Cancion;

/// Windows mide el tiempo en «ticks» de 100 nanosegundos.
const TICKS_POR_SEGUNDO: f64 = 10_000_000.0;
/// Segundos entre 1601 (inicio del reloj de Windows) y 1970.
const SEGUNDOS_1601_A_1970: f64 = 11_644_473_600.0;

fn gestor() -> Option<Gestor> {
    Gestor::RequestAsync().ok()?.join().ok()
}

/// La sesión a mostrar: la que está sonando; si ninguna suena, la que Windows marca como actual.
fn sesion() -> Option<Sesion> {
    let gestor = gestor()?;
    if let Ok(sesiones) = gestor.GetSessions() {
        let total = sesiones.Size().unwrap_or(0);
        for i in 0..total {
            if let Ok(s) = sesiones.GetAt(i) {
                if sonando(&s) {
                    return Some(s);
                }
            }
        }
    }
    gestor.GetCurrentSession().ok()
}

fn sonando(s: &Sesion) -> bool {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .map(|e| e == EstadoReproduccion::Playing)
        .unwrap_or(false)
}

/// Nombre legible de la app a partir de su identificador de Windows.
fn nombre_app(id: &str) -> String {
    let id = id.to_lowercase();
    let nombre = if id.contains("spotify") {
        "Spotify"
    } else if id.contains("applemusic") || id.contains("itunes") {
        "Apple Music"
    } else if id.contains("chrome") || id.contains("msedge") || id.contains("brave") || id.contains("firefox") || id.contains("opera") {
        "Navegador"
    } else {
        "Música"
    };
    nombre.into()
}

fn ahora_en_segundos_1601() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
        + SEGUNDOS_1601_A_1970
}

pub fn actual() -> Option<Cancion> {
    let s = sesion()?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let titulo = props.Title().ok()?.to_string();
    if titulo.trim().is_empty() {
        return None;
    }
    let artista = props.Artist().map(|a| a.to_string()).unwrap_or_default();
    let app = nombre_app(&s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default());
    let reproduciendo = sonando(&s);

    let (mut posicion, mut duracion) = (0.0, 0.0);
    if let Ok(t) = s.GetTimelineProperties() {
        let inicio = t.StartTime().map(|x| x.Duration as f64).unwrap_or(0.0);
        let fin = t.EndTime().map(|x| x.Duration as f64).unwrap_or(0.0);
        duracion = ((fin - inicio) / TICKS_POR_SEGUNDO).max(0.0);
        posicion = (t.Position().map(|x| x.Duration as f64).unwrap_or(0.0) - inicio) / TICKS_POR_SEGUNDO;
        // Windows actualiza la posición de vez en cuando: sumamos lo que pasó desde entonces.
        if reproduciendo {
            if let Ok(cuando) = t.LastUpdatedTime() {
                let pasado = ahora_en_segundos_1601() - cuando.UniversalTime as f64 / TICKS_POR_SEGUNDO;
                if (0.0..3600.0).contains(&pasado) {
                    posicion += pasado;
                }
            }
        }
        if duracion > 0.0 {
            posicion = posicion.clamp(0.0, duracion);
        }
    }

    Some(Cancion {
        clave: format!("{app}|{titulo}|{artista}"),
        app,
        reproduciendo,
        titulo,
        artista,
        posicion: posicion.max(0.0),
        duracion,
        control: true,
    })
}

/// accion: "alternar" (play/pausa), "siguiente" o "anterior".
pub fn controlar(accion: &str) -> Result<(), String> {
    let s = sesion().ok_or("No hay música sonando.")?;
    let operacion = match accion {
        "alternar" => s.TryTogglePlayPauseAsync(),
        "siguiente" => s.TrySkipNextAsync(),
        "anterior" => s.TrySkipPreviousAsync(),
        _ => return Err("Acción desconocida.".into()),
    };
    let ok = operacion.and_then(|o| o.join()).unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err("Esa app no dejó controlar la música.".into())
    }
}

/// Mueve la canción a un segundo concreto (la barra de progreso).
pub fn mover(segundos: f64) -> Result<(), String> {
    let s = sesion().ok_or("No hay música sonando.")?;
    let inicio = s
        .GetTimelineProperties()
        .and_then(|t| t.StartTime())
        .map(|x| x.Duration)
        .unwrap_or(0);
    let destino = inicio + (segundos.max(0.0) * TICKS_POR_SEGUNDO) as i64;
    let ok = s
        .TryChangePlaybackPositionAsync(destino)
        .and_then(|o| o.join())
        .unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err("Esa app no deja adelantar la canción.".into())
    }
}

/// Imagen de la portada (bytes PNG/JPEG), si la app la comparte.
pub fn portada() -> Option<Vec<u8>> {
    let s = sesion()?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let flujo = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let tamano = flujo.Size().ok()? as u32;
    if tamano == 0 || tamano > 8_000_000 {
        return None;
    }
    let lector = DataReader::CreateDataReader(&flujo.GetInputStreamAt(0).ok()?).ok()?;
    let leidos = lector.LoadAsync(tamano).ok()?.join().ok()?;
    let mut bytes = vec![0u8; leidos as usize];
    lector.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}
