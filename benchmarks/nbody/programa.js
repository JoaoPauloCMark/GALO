// n-body: simulação de 5 planetas (decimais e campos de objetos)
const PI = 3.141592653589793;
const MASSA_SOLAR = 4 * PI * PI;
const DIAS_POR_ANO = 365.24;

class Corpo {
  constructor(x, y, z, vx, vy, vz, massa) {
    this.x = x; this.y = y; this.z = z;
    this.vx = vx; this.vy = vy; this.vz = vz;
    this.massa = massa;
  }
}

function corpos() {
  return [
    new Corpo(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, MASSA_SOLAR),
    new Corpo(4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
      1.66007664274403694e-03 * DIAS_POR_ANO, 7.69901118419740425e-03 * DIAS_POR_ANO,
      -6.90460016972063023e-05 * DIAS_POR_ANO, 9.54791938424326609e-04 * MASSA_SOLAR),
    new Corpo(8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
      -2.76742510726862411e-03 * DIAS_POR_ANO, 4.99852801234917238e-03 * DIAS_POR_ANO,
      2.30417297573763929e-05 * DIAS_POR_ANO, 2.85885980666130812e-04 * MASSA_SOLAR),
    new Corpo(1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
      2.96460137564761618e-03 * DIAS_POR_ANO, 2.37847173959480950e-03 * DIAS_POR_ANO,
      -2.96589568540237556e-05 * DIAS_POR_ANO, 4.36624404335156298e-05 * MASSA_SOLAR),
    new Corpo(1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
      2.68067772490389322e-03 * DIAS_POR_ANO, 1.62824170038242295e-03 * DIAS_POR_ANO,
      -9.51592254519715870e-05 * DIAS_POR_ANO, 5.15138902046611451e-05 * MASSA_SOLAR),
  ];
}

function ajustarMomento(cs) {
  let px = 0.0, py = 0.0, pz = 0.0;
  for (const c of cs) {
    px += c.vx * c.massa;
    py += c.vy * c.massa;
    pz += c.vz * c.massa;
  }
  cs[0].vx = -px / MASSA_SOLAR;
  cs[0].vy = -py / MASSA_SOLAR;
  cs[0].vz = -pz / MASSA_SOLAR;
}

function energia(cs) {
  let e = 0.0;
  const n = cs.length;
  for (let i = 0; i < n; i++) {
    const a = cs[i];
    e += 0.5 * a.massa * (a.vx * a.vx + a.vy * a.vy + a.vz * a.vz);
    for (let j = i + 1; j < n; j++) {
      const b = cs[j];
      const dx = a.x - b.x, dy = a.y - b.y, dz = a.z - b.z;
      e -= (a.massa * b.massa) / Math.sqrt(dx * dx + dy * dy + dz * dz);
    }
  }
  return e;
}

function avançar(cs, dt) {
  const n = cs.length;
  for (let i = 0; i < n; i++) {
    const a = cs[i];
    for (let j = i + 1; j < n; j++) {
      const b = cs[j];
      const dx = a.x - b.x, dy = a.y - b.y, dz = a.z - b.z;
      const d2 = dx * dx + dy * dy + dz * dz;
      const mag = dt / (d2 * Math.sqrt(d2));
      a.vx -= dx * b.massa * mag;
      a.vy -= dy * b.massa * mag;
      a.vz -= dz * b.massa * mag;
      b.vx += dx * a.massa * mag;
      b.vy += dy * a.massa * mag;
      b.vz += dz * a.massa * mag;
    }
  }
  for (const c of cs) {
    c.x += dt * c.vx;
    c.y += dt * c.vy;
    c.z += dt * c.vz;
  }
}

const N = 50000;
const cs = corpos();
ajustarMomento(cs);
console.log(energia(cs).toFixed(9));
for (let k = 0; k < N; k++) {
  avançar(cs, 0.01);
}
console.log(energia(cs).toFixed(9));
