//! Sylvie: asistente en el notch.
//!
//! Módulos:
//! - notch          → ventana del notch (posición, cursor, estados)
//! - bandeja        → ícono en la barra de menú y su menú
//! - configuracion  → ventana de Configuración y ajustes guardados
//! - secretos       → Llavero / Administrador de credenciales
//! - notion         → API de Notion
//! - avisos         → revisión periódica de Notion y avisos al notch
//! - claude         → chat con Claude Code (modo no interactivo, solo Notion) e historial
//! - musica         → lo que suena en Spotify / Apple Music y sus controles
//! - archivos       → bandeja de archivos del notch y AirDrop
//! - sistema        → inactividad (para dormir) y desbloqueo de pantalla (para saludar)
//! - calendario     → lee Google Calendar desde su dirección secreta iCal
//! - integraciones  → conectar Calendar / ClickUp / Asana / Trello, conectores de Claude, abrir apps
//! - planner        → Microsoft Planner (inicio de sesión con código)
//! - spotify        → corazón de Spotify («Tus me gusta») con la API web oficial
//! - navegador      → YouTube / YouTube Music en Chrome, Brave, Edge y Safari
//! - llamadas       → indicador «en llamada» (Zoom, Teams, Google Meet, Discord)
//! - grabadora      → grabar voz, grabar pantalla y capturas
//! - mezclador      → volumen general, micrófono y apps
//! - portapapeles   → historial de lo copiado (solo en memoria)

mod archivos;
#[cfg(windows)]
mod audio_windows;
mod avisos;
mod bandeja;
mod calendario;
mod claves_publicas;
mod claude;
mod configuracion;
mod grabadora;
mod integraciones;
mod llamadas;
mod mezclador;
mod musica;
#[cfg(windows)]
mod musica_windows;
mod navegador;
mod notch;
mod notion;
mod planner;
mod portapapeles;
mod reservas;
mod secretos;
mod sistema;
mod spotify;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        // Abrir al iniciar sesión (Mac: LaunchAgent; Windows: registro de inicio).
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(notch::Compartido::nuevo())
        .manage(avisos::EstadoAvisos::default())
        .manage(claude::EstadoClaude::default())
        .manage(musica::EstadoMusica::default())
        .manage(configuracion::SeccionPendiente::default())
        .manage(planner::EstadoPlanner::default())
        .manage(spotify::EstadoSpotify::default())
        .invoke_handler(tauri::generate_handler![
            notch::fijar_zonas,
            notch::soltar_mascota,
            notch::enfocar,
            configuracion::abrir_configuracion,
            configuracion::tomar_seccion,
            configuracion::hay_token,
            configuracion::guardar_token,
            configuracion::probar_conexion,
            configuracion::borrar_token,
            configuracion::listar_bases,
            configuracion::leer_ajustes,
            configuracion::guardar_ajustes,
            configuracion::inicio_automatico,
            configuracion::fijar_inicio_automatico,
            configuracion::modo_desarrollo,
            avisos::avisos_recientes,
            avisos::revisar_ahora,
            avisos::abrir_en_notion,
            claude::enviar_pedido,
            claude::cancelar_pedido,
            claude::historial,
            musica::musica_actual,
            musica::controlar_musica,
            musica::mover_musica,
            musica::favorito_musica,
            musica::portada_musica,
            archivos::enviar_por_airdrop,
            archivos::mostrar_en_finder,
            sistema::segundos_inactivo,
            integraciones::estado_conexiones,
            integraciones::conectar_app,
            integraciones::desconectar_app,
            integraciones::eventos_calendario,
            integraciones::tareas_pendientes,
            integraciones::conectores_claude,
            integraciones::permitir_conector,
            integraciones::abrir_enlace,
            integraciones::abrir_app,
            integraciones::logins_listos,
            reservas::reservas,
            llamadas::llamada_actual,
            llamadas::llamada_volver,
            llamadas::llamada_salir,
            reservas::contentboard_conectar,
            reservas::contentboard_desconectar,
            planner::planner_iniciar,
            planner::planner_cancelar,
            spotify::spotify_iniciar,
            spotify::spotify_cancelar,
            grabadora::grabacion_actual,
            grabadora::grabar_voz_iniciar,
            grabadora::grabar_pantalla_iniciar,
            grabadora::grabar_pausar,
            grabadora::grabar_detener,
            grabadora::capturar,
            mezclador::mezclador,
            mezclador::mezclador_volumen,
            mezclador::mezclador_silenciar,
            mezclador::microfono_estado,
            portapapeles::portapapeles_lista,
            portapapeles::portapapeles_activar,
            portapapeles::portapapeles_copiar,
            portapapeles::portapapeles_fijar,
            portapapeles::portapapeles_borrar,
            portapapeles::copiar_archivos,
        ])
        .setup(|app| {
            // En Mac: sin ícono en el Dock; Sylvie vive en la barra de menú.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            bandeja::crear(app.handle())?;
            notch::iniciar(app.handle())?;
            avisos::iniciar(app.handle().clone());
            navegador::fijar_activo(configuracion::leer(app.handle()).youtube);
            musica::iniciar(app.handle().clone());
            llamadas::iniciar(app.handle().clone());
            portapapeles::iniciar(app.handle().clone());
            sistema::escuchar_desbloqueo(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Error al iniciar Sylvie")
        .run(|_app, evento| {
            // Al cerrar Sylvie: guardar lo que se grababa y que el micrófono no se quede silenciado.
            if let tauri::RunEvent::Exit = evento {
                grabadora::al_salir();
                mezclador::soltar_microfono();
            }
        });
}
