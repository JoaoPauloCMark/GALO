# pidigits: dígitos de pi pelo algoritmo de torneira (inteiros sem limite de tamanho)
def pi_digitos(total)
  i = k = linha = 0
  k1 = 1
  n, a, d, t, u = 1, 0, 1, 0, 0
  loop do
    k += 1
    t = n * 2
    n *= k
    a += t
    k1 += 2
    a *= k1
    d *= k1
    next unless a >= n

    t = (n * 3 + a) / d
    u = (n * 3 + a) % d + n
    next unless d > u

    linha = linha * 10 + t
    i += 1
    if i % 10 == 0
      puts format("%010d\t:%d", linha, i)
      linha = 0
    end
    return if i >= total

    a -= d * t
    a *= 10
    n *= 10
  end
end

pi_digitos(1000)
