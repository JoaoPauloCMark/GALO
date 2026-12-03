// ordenar: ordena uma lista grande de inteiros
const IM = 139968, IA = 3877, IC = 29573;

function gerar(n) {
  const numeros = [];
  let semente = 42;
  for (let k = 0; k < n; k++) {
    semente = (semente * IA + IC) % IM;
    const alto = semente;
    semente = (semente * IA + IC) % IM;
    numeros.push(alto * IM + semente);
  }
  return numeros;
}

const n = 400000;
const ordenados = gerar(n).sort((x, y) => x - y);
let soma = 0;
for (let i = 0; i < n; i += 1000) {
  soma = (soma + ordenados[i] * (Math.floor(i / 1000) + 1)) % 1000000007;
}
console.log(ordenados[0], ordenados[n / 2], ordenados[n - 1], soma);
