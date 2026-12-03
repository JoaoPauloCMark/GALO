// pidigits: dígitos de pi pelo algoritmo de torneira (inteiros sem limite de tamanho)
function piDigitos(total) {
  let i = 0;
  let linha = 0;
  let k = 0n;
  let k1 = 1n;
  let n = 1n, a = 0n, d = 1n, t = 0n, u = 0n;
  while (true) {
    k += 1n;
    t = n * 2n;
    n *= k;
    a += t;
    k1 += 2n;
    a *= k1;
    d *= k1;
    if (a >= n) {
      // aqui n * 3 + a e d são positivos: "/" e "%" de BigInt coincidem com "//" e "%" do Python
      t = (n * 3n + a) / d;
      u = ((n * 3n + a) % d) + n;
      if (d > u) {
        linha = linha * 10 + Number(t);
        i++;
        if (i % 10 === 0) {
          console.log(`${String(linha).padStart(10, "0")}\t:${i}`);
          linha = 0;
        }
        if (i >= total) {
          return;
        }
        a -= d * t;
        a *= 10n;
        n *= 10n;
      }
    }
  }
}

piDigitos(1000);
