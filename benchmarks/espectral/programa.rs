// spectral-norm: autovalor de uma matriz infinita (decimais e chamadas de função)
fn a(i: usize, j: usize) -> f64 {
    1.0 / ((i + j) * (i + j + 1) / 2 + i + 1) as f64
}

fn mult_av(v: &[f64], n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let mut s = 0.0;
            for j in 0..n {
                s += a(i, j) * v[j];
            }
            s
        })
        .collect()
}

fn mult_atv(v: &[f64], n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let mut s = 0.0;
            for j in 0..n {
                s += a(j, i) * v[j];
            }
            s
        })
        .collect()
}

fn mult_atav(v: &[f64], n: usize) -> Vec<f64> {
    mult_atv(&mult_av(v, n), n)
}

fn main() {
    const N: usize = 150;
    let mut u = vec![1.0; N];
    let mut v = vec![0.0; N];
    for _ in 0..10 {
        v = mult_atav(&u, N);
        u = mult_atav(&v, N);
    }
    let mut vbv = 0.0;
    let mut vv = 0.0;
    for i in 0..N {
        vbv += u[i] * v[i];
    }
    for i in 0..N {
        vv += v[i] * v[i];
    }
    println!("{:.9}", (vbv / vv).sqrt());
}
