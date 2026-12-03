// n-body: simulação de 5 planetas (decimais e campos de estruturas)
const PI: f64 = 3.141592653589793;
const MASSA_SOLAR: f64 = 4.0 * PI * PI;
const DIAS_POR_ANO: f64 = 365.24;

struct Corpo {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    massa: f64,
}

fn corpo(x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, massa: f64) -> Corpo {
    Corpo { x, y, z, vx, vy, vz, massa }
}

fn corpos() -> Vec<Corpo> {
    vec![
        corpo(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, MASSA_SOLAR),
        corpo(4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
              1.66007664274403694e-03 * DIAS_POR_ANO, 7.69901118419740425e-03 * DIAS_POR_ANO,
              -6.90460016972063023e-05 * DIAS_POR_ANO, 9.54791938424326609e-04 * MASSA_SOLAR),
        corpo(8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
              -2.76742510726862411e-03 * DIAS_POR_ANO, 4.99852801234917238e-03 * DIAS_POR_ANO,
              2.30417297573763929e-05 * DIAS_POR_ANO, 2.85885980666130812e-04 * MASSA_SOLAR),
        corpo(1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
              2.96460137564761618e-03 * DIAS_POR_ANO, 2.37847173959480950e-03 * DIAS_POR_ANO,
              -2.96589568540237556e-05 * DIAS_POR_ANO, 4.36624404335156298e-05 * MASSA_SOLAR),
        corpo(1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
              2.68067772490389322e-03 * DIAS_POR_ANO, 1.62824170038242295e-03 * DIAS_POR_ANO,
              -9.51592254519715870e-05 * DIAS_POR_ANO, 5.15138902046611451e-05 * MASSA_SOLAR),
    ]
}

fn ajustar_momento(cs: &mut [Corpo]) {
    let (mut px, mut py, mut pz) = (0.0, 0.0, 0.0);
    for c in cs.iter() {
        px += c.vx * c.massa;
        py += c.vy * c.massa;
        pz += c.vz * c.massa;
    }
    cs[0].vx = -px / MASSA_SOLAR;
    cs[0].vy = -py / MASSA_SOLAR;
    cs[0].vz = -pz / MASSA_SOLAR;
}

fn energia(cs: &[Corpo]) -> f64 {
    let mut e = 0.0;
    let n = cs.len();
    for i in 0..n {
        let a = &cs[i];
        e += 0.5 * a.massa * (a.vx * a.vx + a.vy * a.vy + a.vz * a.vz);
        for b in &cs[i + 1..n] {
            let (dx, dy, dz) = (a.x - b.x, a.y - b.y, a.z - b.z);
            e -= a.massa * b.massa / (dx * dx + dy * dy + dz * dz).sqrt();
        }
    }
    e
}

fn avancar(cs: &mut [Corpo], dt: f64) {
    let n = cs.len();
    for i in 0..n {
        let (esq, dir) = cs.split_at_mut(i + 1);
        let a = &mut esq[i];
        for b in dir.iter_mut() {
            let (dx, dy, dz) = (a.x - b.x, a.y - b.y, a.z - b.z);
            let d2 = dx * dx + dy * dy + dz * dz;
            let mag = dt / (d2 * d2.sqrt());
            a.vx -= dx * b.massa * mag;
            a.vy -= dy * b.massa * mag;
            a.vz -= dz * b.massa * mag;
            b.vx += dx * a.massa * mag;
            b.vy += dy * a.massa * mag;
            b.vz += dz * a.massa * mag;
        }
    }
    for c in cs.iter_mut() {
        c.x += dt * c.vx;
        c.y += dt * c.vy;
        c.z += dt * c.vz;
    }
}

fn main() {
    const N: usize = 50000;
    let mut cs = corpos();
    ajustar_momento(&mut cs);
    println!("{:.9}", energia(&cs));
    for _ in 0..N {
        avancar(&mut cs, 0.01);
    }
    println!("{:.9}", energia(&cs));
}
