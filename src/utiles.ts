// ── Pestaña «Útiles»: grabar, enfoque, copiado, volumen y llamada ────────────
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { dibujarPlanta, Enredadera } from "./planta";

export type Util = "grabar" | "enfoque" | "copiado" | "volumen" | "llamada";
type Grabacion = { tipo: "voz" | "pantalla"; lleva: number; pausada: boolean };
type Canal = { id: string; nombre: string; volumen: number; silencio: boolean };
type Copia = { id: number; tipo: "texto" | "enlace" | "imagen" | "archivos"; vista: string; detalle: string; miniatura: string | null; cuando: number; fijo: boolean };
type LlamadaActiva = { app: string; desde: number; puede_salir: boolean } | null;
type Proxima = { titulo: string; inicio: string; enlace: string | null } | null;

/** Lo que esta pestaña necesita del resto de Sylvie (main.ts). */
export type Ganchos = {
  visible: () => boolean; // ¿la pestaña Útiles está a la vista?
  abrir: () => void; // abre el panel en Útiles
  cerrar: () => void;
  refrescar: () => void; // vuelve a medir el notch
  toast: (titulo: string, cuerpo: string, accion: string, alTocar: () => void, ms?: number) => void;
  aBandeja: (ruta: string) => void;
  verBandeja: () => void;
  feliz: (ms: number) => void;
  proximaReunion: () => Proxima;
};

export const ES_WINDOWS = navigator.userAgent.includes("Windows");
const $ = <T extends HTMLElement>(s: string) => document.querySelector<T>(s)!;
const dos = (n: number) => String(n).padStart(2, "0");

export function reloj(seg: number) {
  const s = Math.max(0, Math.floor(seg));
  const h = Math.floor(s / 3600);
  return h ? `${h}:${dos(Math.floor((s % 3600) / 60))}:${dos(s % 60)}` : `${Math.floor(s / 60)}:${dos(s % 60)}`;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, clase = "", texto = "") {
  const e = document.createElement(tag);
  if (clase) e.className = clase;
  if (texto) e.textContent = texto;
  return e;
}

const svg = (d: string) => `<svg viewBox="0 0 24 24" aria-hidden="true">${d}</svg>`;
const MIC = '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>';
const ICONO = {
  mic: svg(MIC),
  micNo: svg(`${MIC}<path d="M4 4l16 16"/>`),
  sonido: svg('<path d="M4 10v4h3.5L12 18V6L7.5 10z"/><path d="M15.5 9.5a4 4 0 0 1 0 5M18 7a7.5 7.5 0 0 1 0 10"/>'),
  mudo: svg('<path d="M4 10v4h3.5L12 18V6L7.5 10z"/><path d="M16 9.5l5 5M21 9.5l-5 5"/>'),
  texto: svg('<path d="M5 7h14M5 12h14M5 17h8"/>'),
  enlace: svg('<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3A4 4 0 0 0 11 18.7l1-1"/>'),
  imagen: svg('<rect x="4" y="5" width="16" height="14" rx="2.5"/><circle cx="9" cy="10" r="1.5"/><path d="M5 17l5-4.5 3 2.5 3-3 3.5 3.5"/>'),
  archivos: svg('<path d="M7 3.5h7l4 4V20.5H7z"/><path d="M14 3.5v4h4"/>'),
  alfiler: svg('<path d="M9 4h6l-1 6 3 3H7l3-3z"/><path d="M12 13v7"/>'),
};

let g: Ganchos;
let util: Util = "grabar";
let avisado = "";

// ══ Lo que está «vivo» (se ve en el notch cerrado) ═════════════
function vivo(): { tipo: "voz" | "pantalla" | "enfoque"; texto: string } | null {
  if (grabacion) return { tipo: grabacion.tipo, texto: reloj(grabado() / 1000) };
  if (enfoque && enfoque.enNotch) return { tipo: "enfoque", texto: reloj(Math.ceil(queda() / 1000)) };
  return null;
}
export const hayVivo = () => vivo() !== null;
/** Con el enfoque en marcha y «Sin avisos», Sylvie no te interrumpe con Notion ni canciones. */
export const enSilencio = () => !!enfoque && enfoque.fase === "enfoque" && !enfoque.pausa && enfoque.sinAvisos;

function dibujarVivo() {
  const v = vivo();
  const clave = v?.tipo ?? "";
  document.querySelectorAll<HTMLElement>(".vivo").forEach((b) => {
    b.dataset.tipo = clave;
    b.title = !v ? "" : v.tipo === "enfoque" ? "Ver el enfoque" : "Terminar y guardar";
    b.querySelector("b")!.textContent = v?.texto ?? "";
  });
  if (clave !== avisado) {
    avisado = clave;
    document.body.classList.toggle("vivo-activo", !!v);
    g.refrescar();
  }
}

// ══ Grabar ═════════════════════════════════════════════════════
let grabacion: (Grabacion & { visto: number }) | null = null;
let ocupado = false;
let enredadera: Enredadera;

const grabado = () => (!grabacion ? 0 : grabacion.lleva + (grabacion.tipo === "pantalla" ? Date.now() - grabacion.visto : 0));

function mensajeGrabar(texto = "", error = false) {
  const m = $("#grabar-mensaje");
  m.textContent = texto || "Se guarda en tu compu y queda lista en la Bandeja.";
  m.classList.toggle("tarde", error);
}

function dibujarGrabar() {
  $("#grabar-reposo").hidden = !!grabacion;
  $("#grabar-activa").hidden = !grabacion;
  if (!grabacion) return;
  const voz = grabacion.tipo === "voz";
  $("#grabar-que").textContent = !voz ? "Grabando la pantalla" : grabacion.pausada ? "En pausa" : "Te escucho…";
  $("#grabar-tiempo").textContent = reloj(grabado() / 1000);
  $("#enredadera").hidden = !voz;
  $("#grabar-pantalla-nota").hidden = voz;
  $("#grabar-pausa").hidden = !voz;
  $("#grabar-pausa").textContent = grabacion.pausada ? "Seguir" : "Pausa";
}

function fijarGrabacion(n: Grabacion | null) {
  grabacion = n && { ...n, visto: Date.now() };
  if (n?.tipo === "voz") enredadera.limpiar();
  dibujarGrabar();
  dibujarVivo();
}

async function iniciarGrabacion(tipo: "voz" | "pantalla") {
  if (ocupado || grabacion) return;
  ocupado = true;
  mensajeGrabar(tipo === "voz" ? "Encendiendo el micrófono…" : "Preparando la pantalla…");
  try {
    if (tipo === "voz") fijarGrabacion(await invoke<Grabacion>("grabar_voz_iniciar"));
    else {
      const r = await invoke<Grabacion | null>("grabar_pantalla_iniciar", { conMicrofono: $<HTMLInputElement>("#con-voz").checked });
      fijarGrabacion(r);
      g.cerrar(); // que el panel no salga en el video
    }
    mensajeGrabar();
  } catch (e) {
    mensajeGrabar(String(e), true);
  }
  ocupado = false;
}

async function terminarGrabacion(descartar = false) {
  if (!grabacion || ocupado) return;
  ocupado = true;
  $("#grabar-que").textContent = descartar ? "Borrando…" : "Guardando…";
  try {
    await invoke("grabar_detener", { descartar });
    mensajeGrabar(descartar ? "Listo, no se guardó." : "");
  } catch (e) {
    mensajeGrabar(String(e), true);
  }
  ocupado = false;
  fijarGrabacion(null);
}

async function capturar(modo: string) {
  if (ocupado) return;
  ocupado = true;
  g.cerrar();
  try {
    await invoke("capturar", { modo });
  } catch (e) {
    mensajeGrabar(String(e), true);
    g.toast("Falta un paso para capturar", String(e), "Ver", () => abrirUtil("grabar"), 8000);
  }
  ocupado = false;
}

// ══ Enfoque (la semillita crece mientras te concentras) ════════
type Enfoque = { fase: "enfoque" | "descanso"; total: number; fin: number; pausa: number | null; enNotch: boolean; sinAvisos: boolean };
let enfoque: Enfoque | null = null;
let minutos = 25;
let sesiones = { dia: "", n: 0, min: 0 };
let audio: AudioContext | null = null;

const queda = () => (!enfoque ? 0 : Math.max(0, (enfoque.pausa ?? enfoque.fin - Date.now())));

function leerSesiones() {
  const hoy = new Date().toDateString();
  try {
    const s = JSON.parse(localStorage.getItem("enfoque-hoy") ?? "null");
    if (s?.dia === hoy) sesiones = s;
    minutos = Number(localStorage.getItem("enfoque-min")) || 25;
  } catch {
    /* sin memoria: empieza de cero */
  }
  if (sesiones.dia !== hoy) sesiones = { dia: hoy, n: 0, min: 0 };
}

function recordar(clave: string, valor: string) {
  try {
    localStorage.setItem(clave, valor);
  } catch {
    /* no pasa nada */
  }
}

/** Tres notitas suaves, hechas aquí mismo. */
function campanita() {
  if (!audio) return;
  const t0 = audio.currentTime + 0.05;
  [659.3, 784, 987.8].forEach((f, i) => {
    const o = audio!.createOscillator();
    const v = audio!.createGain();
    o.type = "sine";
    o.frequency.value = f;
    v.gain.setValueAtTime(0, t0 + i * 0.18);
    v.gain.linearRampToValueAtTime(0.16, t0 + i * 0.18 + 0.02);
    v.gain.exponentialRampToValueAtTime(0.0001, t0 + i * 0.18 + 1.1);
    o.connect(v).connect(audio!.destination);
    o.start(t0 + i * 0.18);
    o.stop(t0 + i * 0.18 + 1.2);
  });
}

function empezar(fase: Enfoque["fase"], min: number) {
  audio ??= new AudioContext();
  audio.resume().catch(() => {});
  const total = min * 60_000;
  enfoque = {
    fase,
    total,
    fin: Date.now() + total,
    pausa: null,
    enNotch: $<HTMLInputElement>("#enfoque-notch").checked,
    sinAvisos: $<HTMLInputElement>("#enfoque-silencio").checked,
  };
  dibujarEnfoque();
  dibujarVivo();
}

function pasoEnfoque() {
  if (!enfoque) return;
  if (!enfoque.pausa && queda() <= 0) {
    const { fase, total } = enfoque;
    enfoque = null;
    campanita();
    g.feliz(6000);
    if (fase === "enfoque") {
      leerSesiones();
      sesiones.n += 1;
      sesiones.min += Math.round(total / 60_000);
      recordar("enfoque-hoy", JSON.stringify(sesiones));
      g.toast("¡Floreció! 🌼", `${Math.round(total / 60_000)} minutos de enfoque. Toma un respiro.`, "Descansar 5", () => empezar("descanso", 5), 12_000);
    } else {
      g.toast("Se acabó el descanso", "¿Seguimos con otra semillita?", "Empezar", () => empezar("enfoque", minutos), 12_000);
    }
  }
  if (g.visible() && util === "enfoque") dibujarEnfoque();
}

function dibujarEnfoque() {
  const f = enfoque;
  const avance = f ? 1 - queda() / f.total : 0;
  dibujarPlanta($<HTMLCanvasElement>("#planta"), f?.fase === "descanso" ? 1 : avance);
  $("#enfoque-tiempo").textContent = reloj(f ? Math.ceil(queda() / 1000) : minutos * 60);
  $("#enfoque-fase").textContent = !f
    ? "Elige cuánto rato y planta una semillita."
    : f.pausa
      ? "En pausa"
      : f.fase === "descanso"
        ? "Descanso: estira las piernas"
        : avance < 0.15 ? "La semillita está bajo tierra…" : avance < 0.6 ? "Ya brotó, sigue así" : "Está por florecer";
  $("#enfoque-minutos").hidden = !!f;
  $("#enfoque-opciones").hidden = !!f;
  document.querySelectorAll<HTMLElement>("#enfoque-minutos [data-min]").forEach((b) => b.classList.toggle("activo", Number(b.dataset.min) === minutos));
  $("#enfoque-ir").textContent = !f ? "Empezar" : f.pausa ? "Seguir" : "Pausa";
  $("#enfoque-fin").hidden = !f;
  $("#enfoque-hoy").textContent = sesiones.n ? `Hoy: ${sesiones.n} ${sesiones.n === 1 ? "flor" : "flores"} · ${sesiones.min} min` : "";
}

// ══ Copiado (portapapeles) ═════════════════════════════════════
let copias: Copia[] = [];
let copiadoActivo = false;
let filtro = "todo";

async function cargarCopias() {
  const r = await invoke<{ activo: boolean; elementos: Copia[] }>("portapapeles_lista").catch(() => null);
  if (!r) return;
  copiadoActivo = r.activo;
  copias = r.elementos;
  dibujarCopias();
}

function haceRato(ms: number) {
  const m = Math.floor((Date.now() - ms) / 60_000);
  return m < 1 ? "ahora" : m < 60 ? `${m} min` : `${Math.floor(m / 60)} h`;
}

function dibujarCopias() {
  $("#copiado-apagado").hidden = copiadoActivo;
  $("#copiado-lista").hidden = !copiadoActivo;
  if (!copiadoActivo) return;
  document.querySelectorAll<HTMLElement>("#copiado-filtros button").forEach((b) => b.classList.toggle("activo", b.dataset.filtro === filtro));
  const vistas = copias.filter((c) => filtro === "todo" || c.tipo === filtro || (filtro === "imagen" && c.tipo === "archivos"));
  $("#copias").replaceChildren(
    ...vistas.map((c) => {
      const li = el("li", c.fijo ? "copia fija" : "copia");
      const b = el("button", "copia-ir");
      b.type = "button";
      b.title = "Copiar otra vez";
      const ic = el("span", "copia-ico");
      if (c.miniatura) {
        const img = el("img");
        img.src = c.miniatura;
        img.alt = "";
        ic.append(img);
      } else ic.innerHTML = ICONO[c.tipo];
      const cuando = el("span", "t-mini", haceRato(c.cuando));
      b.append(ic, el("span", "copia-texto", c.vista), el("span", "t-mini", c.detalle), cuando);
      b.addEventListener("click", async () => {
        try {
          await invoke("portapapeles_copiar", { id: c.id });
          cuando.textContent = "¡Copiado!";
          li.classList.add("hecho");
          window.setTimeout(() => li.classList.remove("hecho"), 900);
        } catch (e) {
          cuando.textContent = String(e);
        }
      });
      const fijar = el("button", "copia-btn alfiler");
      fijar.type = "button";
      fijar.title = c.fijo ? "Soltar" : "Dejar siempre arriba";
      fijar.innerHTML = ICONO.alfiler;
      fijar.addEventListener("click", () => invoke("portapapeles_fijar", { id: c.id }).then(cargarCopias));
      const borrar = el("button", "copia-btn", "×");
      borrar.type = "button";
      borrar.title = "Olvidar";
      borrar.addEventListener("click", () => invoke("portapapeles_borrar", { id: c.id }).then(cargarCopias));
      li.append(b, fijar, borrar);
      return li;
    }),
  );
  $("#sin-copias").hidden = vistas.length > 0;
  $("#sin-copias").textContent = copias.length ? "Nada de ese tipo todavía." : "Copia algo y aparecerá aquí.";
}

// ══ Volumen (mezclador) ════════════════════════════════════════
let moviendo: string | null = null;
let ultimoEnvio = 0;
let pendiente: number | undefined;

async function cargarVolumen() {
  const r = await invoke<{ canales: Canal[]; completo: boolean }>("mezclador").catch(() => null);
  if (!r || moviendo) return;
  dibujarVolumen(r.canales, r.completo);
}

function mandarVolumen(id: string, v: number, ya = false) {
  window.clearTimeout(pendiente);
  const mandar = () => {
    ultimoEnvio = Date.now();
    invoke("mezclador_volumen", { id, volumen: v }).catch((e) => ($("#volumen-nota").textContent = String(e)));
  };
  if (ya || Date.now() - ultimoEnvio > 120) mandar();
  else pendiente = window.setTimeout(mandar, 120);
}

function dibujarVolumen(canales: Canal[], completo: boolean) {
  $("#canales").replaceChildren(
    ...canales.map((c) => {
      const li = el("li", c.silencio ? "canal mudo" : "canal");
      const b = el("button", "canal-mudo");
      b.type = "button";
      b.title = c.silencio ? "Activar" : "Silenciar";
      b.innerHTML = c.id === "mic" ? (c.silencio ? ICONO.micNo : ICONO.mic) : c.silencio ? ICONO.mudo : ICONO.sonido;
      b.addEventListener("click", () =>
        invoke("mezclador_silenciar", { id: c.id, silencio: !c.silencio })
          .catch((e) => ($("#volumen-nota").textContent = String(e)))
          .then(cargarVolumen)
          .then(() => dibujarLlamada()),
      );
      const r = el("input", "tallo");
      r.type = "range";
      r.min = "0";
      r.max = "100";
      r.value = String(c.volumen);
      r.setAttribute("aria-label", `Volumen de ${c.nombre}`);
      r.style.setProperty("--p", `${c.volumen}%`);
      const n = el("span", "canal-num", String(c.volumen));
      r.addEventListener("input", () => {
        moviendo = c.id;
        n.textContent = r.value;
        r.style.setProperty("--p", `${r.value}%`);
        li.classList.toggle("mudo", r.value === "0");
        mandarVolumen(c.id, Number(r.value));
      });
      r.addEventListener("change", () => {
        mandarVolumen(c.id, Number(r.value), true);
        window.setTimeout(() => (moviendo = null), 400);
      });
      li.append(b, el("span", "canal-nombre", c.nombre), r, n);
      return li;
    }),
  );
  $("#volumen-nota").textContent = !canales.length
    ? "No pude leer el volumen."
    : completo
      ? "Aparecen las apps que están sonando."
      : "macOS no deja mover el volumen de cada app: aquí salen Spotify, Música y YouTube.";
}

// ══ Llamada ════════════════════════════════════════════════════
let llamada: LlamadaActiva = null;

export function llamadaCambio(l: LlamadaActiva) {
  llamada = l;
  if (g && g.visible() && util === "llamada") dibujarLlamada();
}

async function dibujarLlamada() {
  $("#llamada-si").hidden = !llamada;
  $("#llamada-no").hidden = !!llamada;
  if (llamada) {
    $("#llamada-nombre").textContent = llamada.app;
    $("#llamada-dura").textContent = reloj((Date.now() - llamada.desde) / 1000);
    $("#llamada-salir").hidden = !llamada.puede_salir;
    const mudo = await invoke<boolean | null>("microfono_estado").catch(() => null);
    const b = $<HTMLButtonElement>("#llamada-mic");
    b.disabled = mudo === null;
    b.classList.toggle("mudo", !!mudo);
    b.innerHTML = (mudo ? ICONO.micNo : ICONO.mic) + `<span>${mudo === null ? "Micrófono sin control" : mudo ? "Activar micrófono" : "Silenciar micrófono"}</span>`;
    return;
  }
  const p = g.proximaReunion();
  $("#llamada-proxima").hidden = !p;
  if (p) {
    $("#proxima-titulo").textContent = p.titulo;
    $("#proxima-hora").textContent = new Date(p.inicio).toLocaleString("es", { weekday: "short", hour: "2-digit", minute: "2-digit" });
    $("#proxima-unirse").hidden = !p.enlace;
  }
}

// ══ Navegación de la pestaña ═══════════════════════════════════
export function elegirUtil(u: Util) {
  util = u;
  document.querySelectorAll<HTMLElement>(".riel button").forEach((b) => b.classList.toggle("activo", b.dataset.util === u));
  (["grabar", "enfoque", "copiado", "volumen", "llamada"] as Util[]).forEach((x) => ($(`#u-${x}`).hidden = x !== u));
  alMostrar();
}

export function abrirUtil(u: Util) {
  elegirUtil(u);
  g.abrir();
}

/** Se llama al abrir la pestaña: refresca lo que se ve. */
export function alMostrar() {
  if (util === "grabar") dibujarGrabar();
  else if (util === "enfoque") dibujarEnfoque();
  else if (util === "copiado") cargarCopias();
  else if (util === "volumen") cargarVolumen();
  else dibujarLlamada();
}

export function iniciarUtiles(ganchos: Ganchos) {
  g = ganchos;
  enredadera = new Enredadera($<HTMLCanvasElement>("#enredadera"));
  leerSesiones();

  document.querySelectorAll<HTMLElement>(".riel button").forEach((b) => b.addEventListener("click", () => elegirUtil(b.dataset.util as Util)));
  document.querySelectorAll<HTMLElement>(".vivo").forEach((b) =>
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      if (grabacion) terminarGrabacion();
      else abrirUtil("enfoque");
    }),
  );

  // Grabar
  document.body.classList.toggle("en-windows", ES_WINDOWS);
  $("#grabar-voz").addEventListener("click", () => iniciarGrabacion("voz"));
  $("#grabar-pantalla").addEventListener("click", () => iniciarGrabacion("pantalla"));
  document.querySelectorAll<HTMLElement>("[data-captura]").forEach((b) => b.addEventListener("click", () => capturar(b.dataset.captura!)));
  $("#grabar-guardar").addEventListener("click", () => terminarGrabacion());
  $("#grabar-descartar").addEventListener("click", () => terminarGrabacion(true));
  $("#grabar-pausa").addEventListener("click", async () => {
    if (!grabacion) return;
    const pausar = !grabacion.pausada;
    await invoke("grabar_pausar", { pausar }).catch((e) => mensajeGrabar(String(e), true));
    if (grabacion) grabacion.pausada = pausar;
    dibujarGrabar();
  });
  listen<[number, number]>("nivel-voz", ({ payload: [nivel, ms] }) => {
    if (!grabacion || grabacion.tipo !== "voz") return;
    grabacion.lleva = ms;
    if (!grabacion.pausada) enredadera.crecer(nivel / 1000);
    if (g.visible() && util === "grabar") {
      enredadera.dibujar();
      $("#grabar-tiempo").textContent = reloj(ms / 1000);
    }
  });
  listen("voz-muda", () => {
    if (grabacion) $("#grabar-que").textContent = "No escucho nada: ¿el micrófono tiene permiso?";
  });
  listen("grabacion-cortada", () => fijarGrabacion(null));
  listen<{ tipo: "voz" | "pantalla" | "captura"; ruta: string }>("captura-lista", ({ payload: { tipo, ruta } }) => {
    g.aBandeja(ruta);
    g.feliz(3000);
    const titulo = { voz: "Nota de voz guardada", pantalla: "Video guardado", captura: "Captura lista" }[tipo];
    g.toast(titulo, tipo === "captura" ? "Ya la puedes pegar. También está en la Bandeja." : "Está en la Bandeja, lista para enviar.", "Ver", g.verBandeja, 5000);
  });

  // Enfoque
  document.querySelectorAll<HTMLElement>("#enfoque-minutos [data-min]").forEach((b) =>
    b.addEventListener("click", () => {
      minutos = Number(b.dataset.min);
      recordar("enfoque-min", String(minutos));
      dibujarEnfoque();
    }),
  );
  $("#enfoque-ir").addEventListener("click", () => {
    if (!enfoque) return empezar("enfoque", minutos);
    if (enfoque.pausa) {
      enfoque.fin = Date.now() + enfoque.pausa;
      enfoque.pausa = null;
    } else enfoque.pausa = Math.max(1, queda());
    dibujarEnfoque();
  });
  $("#enfoque-fin").addEventListener("click", () => {
    enfoque = null;
    dibujarEnfoque();
    dibujarVivo();
  });

  // Copiado
  $("#copiado-activar").addEventListener("click", () => invoke("portapapeles_activar", { activo: true }).then(cargarCopias));
  $("#copiado-apagar").addEventListener("click", () => invoke("portapapeles_activar", { activo: false }).then(cargarCopias));
  $("#copiado-limpiar").addEventListener("click", () => invoke("portapapeles_borrar", { id: null }).then(cargarCopias));
  document.querySelectorAll<HTMLElement>("#copiado-filtros button").forEach((b) =>
    b.addEventListener("click", () => {
      filtro = b.dataset.filtro!;
      dibujarCopias();
    }),
  );
  listen("portapapeles", () => {
    if (g.visible() && util === "copiado") cargarCopias();
  });

  // Llamada
  const fallo = (e: unknown) => ($("#llamada-mensaje").textContent = String(e));
  $("#llamada-mic").addEventListener("click", async () => {
    const mudo = $("#llamada-mic").classList.contains("mudo");
    await invoke("mezclador_silenciar", { id: "mic", silencio: !mudo }).catch(fallo);
    dibujarLlamada();
  });
  $("#llamada-volver").addEventListener("click", () => invoke("llamada_volver").catch(fallo));
  $("#llamada-salir").addEventListener("click", () => invoke("llamada_salir").catch(fallo));
  $("#meet-nueva").addEventListener("click", () => invoke("abrir_enlace", { url: "https://meet.google.com/new" }).catch(fallo));
  $("#abrir-discord").addEventListener("click", () => invoke("abrir_app", { cual: "discord" }).catch(fallo));
  $("#proxima-unirse").addEventListener("click", () => {
    const url = g.proximaReunion()?.enlace;
    if (url) invoke("abrir_enlace", { url }).catch(fallo);
  });

  invoke<Grabacion | null>("grabacion_actual").then(fijarGrabacion).catch(() => {});
  elegirUtil("grabar");
  mensajeGrabar();

  window.setInterval(() => {
    pasoEnfoque();
    dibujarVivo();
    if (!g.visible()) return;
    if (util === "grabar" && grabacion?.tipo === "pantalla") $("#grabar-tiempo").textContent = reloj(grabado() / 1000);
    if (util === "llamada" && llamada) $("#llamada-dura").textContent = reloj((Date.now() - llamada.desde) / 1000);
  }, 500);
  window.setInterval(() => {
    if (g.visible() && util === "volumen") cargarVolumen();
  }, 2500);
}
