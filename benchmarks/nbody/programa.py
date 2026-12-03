# n-body: simulação de 5 planetas (decimais e campos de objetos)
import math

PI = 3.141592653589793
MASSA_SOLAR = 4 * PI * PI
DIAS_POR_ANO = 365.24


class Corpo:
    def __init__(self, x, y, z, vx, vy, vz, massa):
        self.x, self.y, self.z = x, y, z
        self.vx, self.vy, self.vz = vx, vy, vz
        self.massa = massa


def corpos():
    return [
        Corpo(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, MASSA_SOLAR),
        Corpo(4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
              1.66007664274403694e-03 * DIAS_POR_ANO, 7.69901118419740425e-03 * DIAS_POR_ANO,
              -6.90460016972063023e-05 * DIAS_POR_ANO, 9.54791938424326609e-04 * MASSA_SOLAR),
        Corpo(8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
              -2.76742510726862411e-03 * DIAS_POR_ANO, 4.99852801234917238e-03 * DIAS_POR_ANO,
              2.30417297573763929e-05 * DIAS_POR_ANO, 2.85885980666130812e-04 * MASSA_SOLAR),
        Corpo(1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
              2.96460137564761618e-03 * DIAS_POR_ANO, 2.37847173959480950e-03 * DIAS_POR_ANO,
              -2.96589568540237556e-05 * DIAS_POR_ANO, 4.36624404335156298e-05 * MASSA_SOLAR),
        Corpo(1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
              2.68067772490389322e-03 * DIAS_POR_ANO, 1.62824170038242295e-03 * DIAS_POR_ANO,
              -9.51592254519715870e-05 * DIAS_POR_ANO, 5.15138902046611451e-05 * MASSA_SOLAR),
    ]


def ajustar_momento(cs):
    px = py = pz = 0.0
    for c in cs:
        px += c.vx * c.massa
        py += c.vy * c.massa
        pz += c.vz * c.massa
    cs[0].vx = -px / MASSA_SOLAR
    cs[0].vy = -py / MASSA_SOLAR
    cs[0].vz = -pz / MASSA_SOLAR


def energia(cs):
    e = 0.0
    n = len(cs)
    for i in range(n):
        a = cs[i]
        e += 0.5 * a.massa * (a.vx * a.vx + a.vy * a.vy + a.vz * a.vz)
        for j in range(i + 1, n):
            b = cs[j]
            dx, dy, dz = a.x - b.x, a.y - b.y, a.z - b.z
            e -= a.massa * b.massa / math.sqrt(dx * dx + dy * dy + dz * dz)
    return e


def avançar(cs, dt):
    n = len(cs)
    for i in range(n):
        a = cs[i]
        for j in range(i + 1, n):
            b = cs[j]
            dx, dy, dz = a.x - b.x, a.y - b.y, a.z - b.z
            d2 = dx * dx + dy * dy + dz * dz
            mag = dt / (d2 * math.sqrt(d2))
            a.vx -= dx * b.massa * mag
            a.vy -= dy * b.massa * mag
            a.vz -= dz * b.massa * mag
            b.vx += dx * a.massa * mag
            b.vy += dy * a.massa * mag
            b.vz += dz * a.massa * mag
    for c in cs:
        c.x += dt * c.vx
        c.y += dt * c.vy
        c.z += dt * c.vz


N = 50000
cs = corpos()
ajustar_momento(cs)
print(f"{energia(cs):.9f}")
for _ in range(N):
    avançar(cs, 0.01)
print(f"{energia(cs):.9f}")
