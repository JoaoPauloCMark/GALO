// crivo de Eratóstenes: quantos primos até N (lista de booleanos)
function crivo(n) {
  const primo = new Array(n + 1).fill(true);
  let quantos = 0;
  for (let i = 2; i <= n; i++) {
    if (primo[i]) {
      quantos++;
      for (let k = i * i; k <= n; k += i) {
        primo[k] = false;
      }
    }
  }
  return quantos;
}

console.log(crivo(2000000));
