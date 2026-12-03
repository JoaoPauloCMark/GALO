# spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
import math


def a(i, j):
    return 1.0 / ((i + j) * (i + j + 1) // 2 + i + 1)


def mult_av(v, n):
    return [sum(a(i, j) * v[j] for j in range(n)) for i in range(n)]


def mult_atv(v, n):
    return [sum(a(j, i) * v[j] for j in range(n)) for i in range(n)]


def mult_atav(v, n):
    return mult_atv(mult_av(v, n), n)


N = 150
u = [1.0] * N
v = [0.0] * N
for _ in range(10):
    v = mult_atav(u, N)
    u = mult_atav(v, N)
vbv = sum(u[i] * v[i] for i in range(N))
vv = sum(v[i] * v[i] for i in range(N))
print(f"{math.sqrt(vbv / vv):.9f}")
