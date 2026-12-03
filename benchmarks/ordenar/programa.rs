// ordenar: ordena uma lista grande de inteiros
const IM: i64 = 139968;
const IA: i64 = 3877;
const IC: i64 = 29573;

fn gerar(n: usize) -> Vec<i64> {
    let mut numeros = Vec::new();
    let mut semente = 42;
    for _ in 0..n {
        semente = (semente * IA + IC) % IM;
        let alto = semente;
        semente = (semente * IA + IC) % IM;
        numeros.push(alto * IM + semente);
    }
    numeros
}

fn main() {
    let n = 400000;
    let mut ordenados = gerar(n);
    ordenados.sort_unstable();
    let mut soma: i64 = 0;
    for i in (0..n).step_by(1000) {
        soma = (soma + ordenados[i] * (i / 1000 + 1) as i64) % 1000000007;
    }
    println!("{} {} {} {}", ordenados[0], ordenados[n / 2], ordenados[n - 1], soma);
}
