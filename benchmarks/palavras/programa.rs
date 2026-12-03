// palavras: conta palavras de um texto (dividir texto e mapa de contagem)
use std::collections::HashMap;

const IM: u64 = 139968;
const IA: u64 = 3877;
const IC: u64 = 29573;

fn gerar_texto(n: usize) -> String {
    let mut partes = Vec::new();
    let mut semente = 42;
    for _ in 0..n {
        semente = (semente * IA + IC) % IM;
        partes.push(format!("p{}", semente % 2000));
    }
    partes.join(" ")
}

fn contar_palavras(texto: &str) -> HashMap<&str, usize> {
    let mut contagem = HashMap::new();
    for palavra in texto.split(' ') {
        *contagem.entry(palavra).or_insert(0) += 1;
    }
    contagem
}

fn main() {
    let texto = gerar_texto(300000);
    let contagem = contar_palavras(&texto);
    let mut ordem: Vec<&str> = contagem.keys().copied().collect();
    ordem.sort_by(|a, b| contagem[b].cmp(&contagem[a]).then(a.cmp(b)));
    for palavra in &ordem[..5] {
        println!("{} {}", palavra, contagem[palavra]);
    }
    println!("{}", contagem.len());
}
