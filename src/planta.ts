// ── Dibujos de Sylvie para «Útiles»: la planta del enfoque y la enredadera de la voz ──

const VERDE = "#7ee0b5";
const VERDE2 = "#55b38c";
const OSCURO = "#2f7a5c";
const TIERRA = "#6b4f3a";
const TIERRA2 = "#4d382a";

/** Planta en pixel art de 24×24 que crece con el avance (0 = semilla, 1 = flor). */
export function dibujarPlanta(lienzo: HTMLCanvasElement, avance: number) {
  lienzo.width = 24;
  lienzo.height = 24;
  const c = lienzo.getContext("2d")!;
  const p = (color: string, x: number, y: number, w = 1, h = 1) => {
    c.fillStyle = color;
    c.fillRect(x, y, w, h);
  };
  // Macetita
  p(TIERRA2, 6, 18, 12, 1);
  p("#c97b5a", 5, 19, 14, 1);
  p("#b56a4b", 6, 20, 12, 3);
  p("#96543a", 7, 23, 10, 1);
  p("#e09a7a", 6, 20, 1, 3);
  p(TIERRA, 7, 18, 3, 1);
  p(TIERRA, 13, 18, 2, 1);
  if (avance < 0.12) {
    // Semilla asomando
    p("#e8d3a2", 11, 17, 2, 1);
    return;
  }
  // El tallo sube de a un punto
  const alto = Math.round(2 + Math.min(1, (avance - 0.12) / 0.7) * 9);
  const y0 = 17;
  for (let i = 0; i < alto; i++) p(i % 3 === 2 ? OSCURO : VERDE2, 11 + (i > 5 ? 1 : 0), y0 - i);
  const hoja = (y: number, lado: 1 | -1, grande: boolean) => {
    if (y < y0 - alto + 1) return;
    const x = 11 + (y0 - y > 5 ? 1 : 0);
    const n = grande ? 4 : 3;
    for (let i = 1; i <= n; i++) {
      p(VERDE, x + lado * i, y - (i > 1 ? 1 : 0));
      if (i > 1 && i < n) p(VERDE2, x + lado * i, y);
    }
  };
  hoja(16, -1, false);
  hoja(15, 1, false);
  hoja(13, -1, true);
  hoja(11, 1, true);
  hoja(9, -1, true);
  const cima = y0 - alto;
  const x = alto > 6 ? 12 : 11;
  if (avance < 0.82) {
    p(VERDE, x, cima);
    p(VERDE, x - 1, cima - 1);
    p(VERDE, x + 1, cima - 1);
  } else if (avance < 1) {
    // Capullo
    p(OSCURO, x - 1, cima, 3, 1);
    p("#ff9eb0", x - 1, cima - 2, 3, 2);
    p("#ffc2cd", x, cima - 3);
  } else {
    // Flor
    p("#ff9eb0", x - 1, cima - 4, 3, 5);
    p("#ff9eb0", x - 2, cima - 3, 5, 3);
    p("#ffc2cd", x - 2, cima - 3);
    p("#ffc2cd", x, cima - 4);
    p("#ffd66b", x - 1, cima - 2, 3, 1);
    p("#ffd66b", x, cima - 3, 1, 3);
  }
}

/** La voz hace crecer una enredadera: hablar fuerte da hojas grandes; el silencio, solo tallo. */
export class Enredadera {
  private niveles: number[] = [];
  private readonly paso = 5;

  constructor(private lienzo: HTMLCanvasElement) {}

  limpiar() {
    this.niveles = [];
    this.dibujar();
  }

  crecer(nivel: number) {
    // El oído (y la hoja) nota mejor los cambios suaves con una raíz.
    this.niveles.push(Math.min(1, Math.sqrt(nivel) * 1.15));
    if (this.niveles.length > 4000) this.niveles.splice(0, 2000);
  }

  dibujar() {
    const W = 500;
    const H = 84;
    const z = window.devicePixelRatio || 1;
    if (this.lienzo.width !== W * z) {
      this.lienzo.width = W * z;
      this.lienzo.height = H * z;
    }
    const c = this.lienzo.getContext("2d")!;
    c.setTransform(z, 0, 0, z, 0, 0);
    c.clearRect(0, 0, W, H);
    const total = this.niveles.length;
    const caben = Math.floor((W - 24) / this.paso);
    const desde = Math.max(0, total - caben);
    const X = (i: number) => 8 + (i - desde) * this.paso;
    const Y = (i: number) => H / 2 + Math.sin(i * 0.16) * 7 + Math.sin(i * 0.053) * 5;
    // Guía punteada de lo que falta crecer
    c.strokeStyle = "#2a2b34";
    c.lineWidth = 2;
    c.setLineDash([2, 6]);
    c.beginPath();
    for (let i = total; i <= desde + caben; i++) c.lineTo(X(i), Y(i));
    c.stroke();
    c.setLineDash([]);
    if (total < 2) return;
    // Hojas (detrás del tallo), cada tres pasos y alternando arriba y abajo
    for (let i = desde; i < total; i++) {
      if (i % 3) continue;
      const n = Math.max(this.niveles[i], this.niveles[i - 1] ?? 0, this.niveles[i + 1] ?? 0);
      if (n < 0.1) continue;
      const largo = 5 + n * 27;
      const lado = (i / 3) % 2 ? 1 : -1;
      c.save();
      c.translate(X(i), Y(i));
      c.rotate(lado * (0.95 + 0.25 * Math.sin(i)));
      c.fillStyle = n > 0.62 ? VERDE : n > 0.3 ? VERDE2 : OSCURO;
      c.beginPath();
      c.moveTo(0, 0);
      c.quadraticCurveTo(largo * 0.45, -largo * 0.34, largo, 0);
      c.quadraticCurveTo(largo * 0.45, largo * 0.34, 0, 0);
      c.fill();
      c.restore();
    }
    // Tallo
    c.strokeStyle = VERDE2;
    c.lineWidth = 2.5;
    c.lineCap = "round";
    c.lineJoin = "round";
    c.beginPath();
    for (let i = desde; i < total; i++) c.lineTo(X(i), Y(i));
    c.stroke();
    // Puntita viva
    c.fillStyle = "#d9f7ea";
    c.beginPath();
    c.arc(X(total - 1), Y(total - 1), 3 + this.niveles[total - 1] * 3, 0, 7);
    c.fill();
  }
}
