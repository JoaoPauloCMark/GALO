# mandelbrot: pontos do conjunto numa grade (decimais em laços apertados)
def contar(n):
    dentro = 0
    for y in range(n):
        ci = 2.0 * y / n - 1.0
        for x in range(n):
            cr = 2.0 * x / n - 1.5
            zr = 0.0
            zi = 0.0
            escapou = False
            for _ in range(50):
                tr = zr * zr - zi * zi + cr
                zi = 2.0 * zr * zi + ci
                zr = tr
                if zr * zr + zi * zi > 4.0:
                    escapou = True
                    break
            if not escapou:
                dentro += 1
    return dentro


print(contar(250))
