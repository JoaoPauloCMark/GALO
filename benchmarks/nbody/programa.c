// n-body: simulação de 5 planetas (decimais e campos de objetos)
#include <math.h>
#include <stdio.h>

#define PI 3.141592653589793
#define MASSA_SOLAR (4 * PI * PI)
#define DIAS_POR_ANO 365.24
#define NUM_CORPOS 5

typedef struct {
    double x, y, z;
    double vx, vy, vz;
    double massa;
} Corpo;

static void iniciar_corpos(Corpo cs[NUM_CORPOS]) {
    const Corpo iniciais[NUM_CORPOS] = {
        {0.0, 0.0, 0.0, 0.0, 0.0, 0.0, MASSA_SOLAR},
        {4.84143144246472090e+00, -1.16032004402742839e+00, -1.03622044471123109e-01,
         1.66007664274403694e-03 * DIAS_POR_ANO, 7.69901118419740425e-03 * DIAS_POR_ANO,
         -6.90460016972063023e-05 * DIAS_POR_ANO, 9.54791938424326609e-04 * MASSA_SOLAR},
        {8.34336671824457987e+00, 4.12479856412430479e+00, -4.03523417114321381e-01,
         -2.76742510726862411e-03 * DIAS_POR_ANO, 4.99852801234917238e-03 * DIAS_POR_ANO,
         2.30417297573763929e-05 * DIAS_POR_ANO, 2.85885980666130812e-04 * MASSA_SOLAR},
        {1.28943695621391310e+01, -1.51111514016986312e+01, -2.23307578892655734e-01,
         2.96460137564761618e-03 * DIAS_POR_ANO, 2.37847173959480950e-03 * DIAS_POR_ANO,
         -2.96589568540237556e-05 * DIAS_POR_ANO, 4.36624404335156298e-05 * MASSA_SOLAR},
        {1.53796971148509165e+01, -2.59193146099879641e+01, 1.79258772950371181e-01,
         2.68067772490389322e-03 * DIAS_POR_ANO, 1.62824170038242295e-03 * DIAS_POR_ANO,
         -9.51592254519715870e-05 * DIAS_POR_ANO, 5.15138902046611451e-05 * MASSA_SOLAR},
    };
    for (int i = 0; i < NUM_CORPOS; i++)
        cs[i] = iniciais[i];
}

static void ajustar_momento(Corpo *cs, int n) {
    double px = 0.0, py = 0.0, pz = 0.0;
    for (int i = 0; i < n; i++) {
        px += cs[i].vx * cs[i].massa;
        py += cs[i].vy * cs[i].massa;
        pz += cs[i].vz * cs[i].massa;
    }
    cs[0].vx = -px / MASSA_SOLAR;
    cs[0].vy = -py / MASSA_SOLAR;
    cs[0].vz = -pz / MASSA_SOLAR;
}

static double energia(const Corpo *cs, int n) {
    double e = 0.0;
    for (int i = 0; i < n; i++) {
        const Corpo *a = &cs[i];
        e += 0.5 * a->massa * (a->vx * a->vx + a->vy * a->vy + a->vz * a->vz);
        for (int j = i + 1; j < n; j++) {
            const Corpo *b = &cs[j];
            double dx = a->x - b->x, dy = a->y - b->y, dz = a->z - b->z;
            e -= a->massa * b->massa / sqrt(dx * dx + dy * dy + dz * dz);
        }
    }
    return e;
}

static void avancar(Corpo *cs, int n, double dt) {
    for (int i = 0; i < n; i++) {
        Corpo *a = &cs[i];
        for (int j = i + 1; j < n; j++) {
            Corpo *b = &cs[j];
            double dx = a->x - b->x, dy = a->y - b->y, dz = a->z - b->z;
            double d2 = dx * dx + dy * dy + dz * dz;
            double mag = dt / (d2 * sqrt(d2));
            a->vx -= dx * b->massa * mag;
            a->vy -= dy * b->massa * mag;
            a->vz -= dz * b->massa * mag;
            b->vx += dx * a->massa * mag;
            b->vy += dy * a->massa * mag;
            b->vz += dz * a->massa * mag;
        }
    }
    for (int i = 0; i < n; i++) {
        Corpo *c = &cs[i];
        c->x += dt * c->vx;
        c->y += dt * c->vy;
        c->z += dt * c->vz;
    }
}

int main(void) {
    const int passos = 50000;
    Corpo cs[NUM_CORPOS];
    iniciar_corpos(cs);
    ajustar_momento(cs, NUM_CORPOS);
    printf("%.9f\n", energia(cs, NUM_CORPOS));
    for (int k = 0; k < passos; k++)
        avancar(cs, NUM_CORPOS, 0.01);
    printf("%.9f\n", energia(cs, NUM_CORPOS));
    return 0;
}
