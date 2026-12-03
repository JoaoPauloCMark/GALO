# crivo de Eratóstenes: quantos primos até N (lista de booleanos)
def crivo(n):
    primo = [True] * (n + 1)
    quantos = 0
    for i in range(2, n + 1):
        if primo[i]:
            quantos += 1
            k = i * i
            while k <= n:
                primo[k] = False
                k += i
    return quantos


print(crivo(2000000))
