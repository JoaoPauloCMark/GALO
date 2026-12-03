// mandelbrot: pontos do conjunto numa grade (decimais em laços apertados)
#include <stdbool.h>
#include <stdio.h>

static int contar(int n) {
    int dentro = 0;
    for (int y = 0; y < n; y++) {
        double ci = 2.0 * y / n - 1.0;
        for (int x = 0; x < n; x++) {
            double cr = 2.0 * x / n - 1.5;
            double zr = 0.0;
            double zi = 0.0;
            bool escapou = false;
            for (int i = 0; i < 50; i++) {
                double tr = zr * zr - zi * zi + cr;
                zi = 2.0 * zr * zi + ci;
                zr = tr;
                if (zr * zr + zi * zi > 4.0) {
                    escapou = true;
                    break;
                }
            }
            if (!escapou)
                dentro++;
        }
    }
    return dentro;
}

int main(void) {
    printf("%d\n", contar(250));
    return 0;
}
