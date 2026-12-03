# fannkuch-redux: permutações e inversões de prefixos (listas e laços)
def fannkuch(n):
    perm1 = list(range(n))
    perm = [0] * n
    contagem = [0] * n
    máx_viradas = 0
    soma = 0
    num_perm = 0
    r = n
    while True:
        while r != 1:
            contagem[r - 1] = r
            r -= 1
        for i in range(n):
            perm[i] = perm1[i]
        viradas = 0
        k = perm[0]
        while k != 0:
            i, j = 0, k
            while i < j:
                perm[i], perm[j] = perm[j], perm[i]
                i += 1
                j -= 1
            viradas += 1
            k = perm[0]
        if viradas > máx_viradas:
            máx_viradas = viradas
        soma += viradas if num_perm % 2 == 0 else -viradas
        while True:
            if r == n:
                return soma, máx_viradas
            primeiro = perm1[0]
            for i in range(r):
                perm1[i] = perm1[i + 1]
            perm1[r] = primeiro
            contagem[r] -= 1
            if contagem[r] > 0:
                break
            r += 1
        num_perm += 1


N = 9
soma, máx_viradas = fannkuch(N)
print(soma)
print(f"Pfannkuchen({N}) = {máx_viradas}")
