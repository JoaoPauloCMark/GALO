# pidigits: dígitos de pi pelo algoritmo de torneira (inteiros sem limite de tamanho)
def pi_digitos(total):
    i = k = linha = 0
    k1 = 1
    n, a, d, t, u = 1, 0, 1, 0, 0
    while True:
        k += 1
        t = n * 2
        n *= k
        a += t
        k1 += 2
        a *= k1
        d *= k1
        if a >= n:
            t = (n * 3 + a) // d
            u = (n * 3 + a) % d + n
            if d > u:
                linha = linha * 10 + t
                i += 1
                if i % 10 == 0:
                    print(f"{linha:010d}\t:{i}")
                    linha = 0
                if i >= total:
                    return
                a -= d * t
                a *= 10
                n *= 10


pi_digitos(1000)
