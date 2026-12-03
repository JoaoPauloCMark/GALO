// spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
function a(i, j) {
  return 1.0 / (((i + j) * (i + j + 1)) / 2 + i + 1);
}

function multAv(v, n) {
  const r = new Array(n);
  for (let i = 0; i < n; i++) {
    let s = 0;
    for (let j = 0; j < n; j++) {
      s += a(i, j) * v[j];
    }
    r[i] = s;
  }
  return r;
}

function multAtv(v, n) {
  const r = new Array(n);
  for (let i = 0; i < n; i++) {
    let s = 0;
    for (let j = 0; j < n; j++) {
      s += a(j, i) * v[j];
    }
    r[i] = s;
  }
  return r;
}

function multAtav(v, n) {
  return multAtv(multAv(v, n), n);
}

const N = 150;
let u = new Array(N).fill(1.0);
let v = new Array(N).fill(0.0);
for (let k = 0; k < 10; k++) {
  v = multAtav(u, N);
  u = multAtav(v, N);
}
let vbv = 0;
let vv = 0;
for (let i = 0; i < N; i++) {
  vbv += u[i] * v[i];
}
for (let i = 0; i < N; i++) {
  vv += v[i] * v[i];
}
console.log(Math.sqrt(vbv / vv).toFixed(9));
