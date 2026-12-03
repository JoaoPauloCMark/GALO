// fannkuch-redux: permutações e inversões de prefixos (listas e laços)
function fannkuch(n) {
  const perm1 = Array.from({ length: n }, (_, i) => i);
  const perm = new Array(n).fill(0);
  const contagem = new Array(n).fill(0);
  let máxViradas = 0;
  let soma = 0;
  let numPerm = 0;
  let r = n;
  while (true) {
    while (r !== 1) {
      contagem[r - 1] = r;
      r--;
    }
    for (let i = 0; i < n; i++) {
      perm[i] = perm1[i];
    }
    let viradas = 0;
    let k = perm[0];
    while (k !== 0) {
      let i = 0;
      let j = k;
      while (i < j) {
        const t = perm[i];
        perm[i] = perm[j];
        perm[j] = t;
        i++;
        j--;
      }
      viradas++;
      k = perm[0];
    }
    if (viradas > máxViradas) {
      máxViradas = viradas;
    }
    soma += numPerm % 2 === 0 ? viradas : -viradas;
    while (true) {
      if (r === n) {
        return [soma, máxViradas];
      }
      const primeiro = perm1[0];
      for (let i = 0; i < r; i++) {
        perm1[i] = perm1[i + 1];
      }
      perm1[r] = primeiro;
      contagem[r]--;
      if (contagem[r] > 0) {
        break;
      }
      r++;
    }
    numPerm++;
  }
}

const N = 9;
const [soma, máxViradas] = fannkuch(N);
console.log(soma);
console.log(`Pfannkuchen(${N}) = ${máxViradas}`);
