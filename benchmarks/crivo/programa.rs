// crivo de Eratóstenes: quantos primos até N (vetor de booleanos)
fn crivo(n: usize) -> usize {
    let mut primo = vec![true; n + 1];
    let mut quantos = 0;
    for i in 2..=n {
        if primo[i] {
            quantos += 1;
            let mut k = i * i;
            while k <= n {
                primo[k] = false;
                k += i;
            }
        }
    }
    quantos
}

fn main() {
    println!("{}", crivo(2000000));
}
