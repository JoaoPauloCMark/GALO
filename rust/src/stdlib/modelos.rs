//! Modelos (templates) de texto/HTML com escape automático.
//!
//! Sintaxe:
//!     {{ caminho }}         valor escapado para HTML (seguro para dados do usuário)
//!     {{{ caminho }}}       valor sem escape (use só com HTML confiável)
//!     {% se caminho %} ... {% senão %} ... {% fim %}     (aceita "não caminho")
//!     {% para cada item em caminho %} ... {% fim %}      (também "para cada i, item em ...")
//!     {% inclua "parcial.html" %}                        (outro modelo, com os mesmos dados)
//!     {# comentário #}

use super::*;
use crate::nomes::{py_isspace, py_strip};
use crate::ops;
use crate::unicode::eh_digito_decimal_unicode;

pub fn registrar(r: &mut Registro) {
    r.f("modelo", "texto, [dados]", Some("texto"), Some("modelo(texto_do_modelo, [dados])"), "Preenche um modelo de texto com os dados (mapa ou registro).\n{{ x }} insere o valor com escape HTML; {{{ x }}} sem escape; {% se x %}, {% para cada i em lista %},\n{% inclua \"arquivo\" %} e {% fim %} controlam o modelo.", modelo);
    r.f("renderizar", "caminho, [dados]", Some("texto"), Some("renderizar(arquivo, [dados])"), "Lê um arquivo de modelo (por exemplo, paginas/inicio.html) e o preenche com os dados.\nVeja modelo() para a sintaxe. Inclusões são relativas à pasta do arquivo.", renderizar);
}

enum No {
    Texto(String),
    Valor { caminho: String, escapar: bool, linha: usize },
    Se { caminho: String, negado: bool, entao: Vec<No>, senao: Vec<No>, linha: usize },
    Para { nome: String, nome2: Option<String>, caminho: String, corpo: Vec<No>, linha: usize },
    Inclua { arquivo: String, linha: usize },
}

fn falha_modelo(origem: &str, linha: usize, msg: String, sugestao: Option<&str>) -> Falha {
    let mut e = crate::erros::GaloErro::execucao("G328", format!("Erro no modelo {}, linha {}: {}", origem, linha, msg));
    e.suggestion = sugestao.map(|s| s.to_string());
    Falha::Erro(Box::new(e))
}

fn eh_palavra(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// [^\W\d][\w]*
fn nome_em(cs: &[char], i: usize) -> usize {
    if i >= cs.len() || !eh_palavra(cs[i]) || eh_digito_decimal_unicode(cs[i]) {
        return i;
    }
    let mut j = i + 1;
    while j < cs.len() && eh_palavra(cs[j]) {
        j += 1;
    }
    j
}

fn caminho_valido(c: &str) -> bool {
    let cs: Vec<char> = c.chars().collect();
    let mut i = nome_em(&cs, 0);
    if i == 0 {
        return false;
    }
    while i < cs.len() {
        if cs[i] != '.' {
            return false;
        }
        let j = nome_em(&cs, i + 1);
        if j == i + 1 {
            return false;
        }
        i = j;
    }
    true
}

fn validar(caminho: &str, origem: &str, linha: usize) -> Res<()> {
    if !caminho_valido(caminho) {
        return Err(falha_modelo(
            origem,
            linha,
            format!("'{}' não é um caminho válido.", caminho),
            Some("Modelos aceitam apenas nomes e campos (usuario.nome); faça os cálculos em GALO."),
        ));
    }
    Ok(())
}

/// para\s+cada\s+(NOME)(?:\s*,\s*(NOME))?\s+em\s+(\S+)
fn casar_para(c: &str) -> Option<(String, Option<String>, String)> {
    let cs: Vec<char> = c.chars().collect();
    let ws = |i: usize| -> usize {
        let mut j = i;
        while j < cs.len() && py_isspace(cs[j]) {
            j += 1;
        }
        j
    };
    let palavra = |i: usize, p: &str| -> Option<usize> {
        let pc: Vec<char> = p.chars().collect();
        if cs.len() >= i + pc.len() && cs[i..i + pc.len()] == pc[..] {
            Some(i + pc.len())
        } else {
            None
        }
    };
    let mut i = palavra(0, "para")?;
    let j = ws(i);
    if j == i {
        return None;
    }
    i = palavra(j, "cada")?;
    let j = ws(i);
    if j == i {
        return None;
    }
    let f1 = nome_em(&cs, j);
    if f1 == j {
        return None;
    }
    let nome1: String = cs[j..f1].iter().collect();
    // tenta com segundo nome; se não der, sem ele (a regex volta atrás)
    let resto = |depois: usize| -> Option<String> {
        let k = ws(depois);
        if k == depois {
            return None;
        }
        let k2 = palavra(k, "em")?;
        let k3 = ws(k2);
        if k3 == k2 || k3 >= cs.len() {
            return None;
        }
        if cs[k3..].iter().any(|c| py_isspace(*c)) {
            return None;
        }
        Some(cs[k3..].iter().collect())
    };
    let k = ws(f1);
    if k < cs.len() && cs[k] == ',' {
        let k2 = ws(k + 1);
        let f2 = nome_em(&cs, k2);
        if f2 > k2 {
            let nome2: String = cs[k2..f2].iter().collect();
            if let Some(c3) = resto(f2) {
                return Some((nome1, Some(nome2), c3));
            }
        }
    }
    resto(f1).map(|c3| (nome1, None, c3))
}

/// inclu[ai]\s+"([^"]+)"
fn casar_inclua(c: &str) -> Option<String> {
    let r = c.strip_prefix("inclua").or_else(|| c.strip_prefix("inclui"))?;
    let t = r.trim_start_matches(py_isspace);
    if t.len() == r.len() {
        return None;
    }
    let t = t.strip_prefix('"')?.strip_suffix('"')?;
    if t.is_empty() || t.contains('"') {
        return None;
    }
    Some(t.to_string())
}

fn achar(s: &str, de: usize, padrao: &str) -> Option<usize> {
    s.get(de..)?.find(padrao).map(|p| p + de)
}

/// Próxima etiqueta {{{ }}}, {{ }}, {% %} ou {# #} a partir de `pos` (como a regex do Python).
fn proxima_etiqueta(s: &str, mut pos: usize) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    while pos < b.len() {
        if b[pos] == b'{' {
            let r = &s[pos..];
            if r.starts_with("{{{") {
                if let Some(f) = achar(s, pos + 3, "}}}") {
                    return Some((pos, f + 3));
                }
            }
            if r.starts_with("{{") {
                if let Some(f) = achar(s, pos + 2, "}}") {
                    return Some((pos, f + 2));
                }
            }
            if r.starts_with("{%") {
                if let Some(f) = achar(s, pos + 2, "%}") {
                    return Some((pos, f + 2));
                }
            }
            if r.starts_with("{#") {
                if let Some(f) = achar(s, pos + 2, "#}") {
                    return Some((pos, f + 2));
                }
            }
        }
        pos += 1;
    }
    None
}

enum Bloco {
    Raiz,
    Se,
    Senao,
    Para,
}

fn compilar(texto: &str, origem: &str) -> Res<Vec<No>> {
    // pilha de (tipo, nós acumulados, nó aberto, linha)
    struct Aberto {
        tipo: Bloco,
        nos: Vec<No>,
        no: Option<No>,
        linha: usize,
        entao: Vec<No>,
    }
    let mut pilha: Vec<Aberto> = vec![Aberto { tipo: Bloco::Raiz, nos: Vec::new(), no: None, linha: 1, entao: Vec::new() }];
    let mut pos = 0;
    while let Some((ini, fim)) = proxima_etiqueta(texto, pos) {
        let linha = texto[..ini].bytes().filter(|b| *b == b'\n').count() + 1;
        if ini > pos {
            pilha.last_mut().unwrap().nos.push(No::Texto(texto[pos..ini].to_string()));
        }
        pos = fim;
        let tag = &texto[ini..fim];
        if tag.starts_with("{#") {
            continue;
        }
        if tag.starts_with("{{{") {
            let caminho = py_strip(&tag[3..tag.len() - 3]).to_string();
            validar(&caminho, origem, linha)?;
            pilha.last_mut().unwrap().nos.push(No::Valor { caminho, escapar: false, linha });
        } else if tag.starts_with("{{") {
            let caminho = py_strip(&tag[2..tag.len() - 2]).to_string();
            validar(&caminho, origem, linha)?;
            pilha.last_mut().unwrap().nos.push(No::Valor { caminho, escapar: true, linha });
        } else {
            let comando = py_strip(&tag[2..tag.len() - 2]).to_string();
            let palavras: Vec<String> = super::texto::dividir_espacos(&comando);
            if palavras.is_empty() {
                return Err(falha_modelo(origem, linha, "comando vazio {% %}.".into(), None));
            }
            let chave = palavras[0].as_str();
            match chave {
                "se" => {
                    let negado = palavras.len() > 1 && (palavras[1] == "não" || palavras[1] == "nao");
                    let resto: Vec<&String> = if negado { palavras[2..].iter().collect() } else { palavras[1..].iter().collect() };
                    if resto.len() != 1 {
                        return Err(falha_modelo(
                            origem,
                            linha,
                            format!("o 'se' do modelo aceita apenas um caminho: {{% se caminho %}} (recebeu '{}').", comando),
                            Some("Calcule a condição em GALO e passe o resultado nos dados do modelo."),
                        ));
                    }
                    validar(resto[0], origem, linha)?;
                    pilha.push(Aberto {
                        tipo: Bloco::Se,
                        nos: Vec::new(),
                        no: Some(No::Se { caminho: resto[0].clone(), negado, entao: Vec::new(), senao: Vec::new(), linha }),
                        linha,
                        entao: Vec::new(),
                    });
                }
                "senão" | "senao" => {
                    if !matches!(pilha.last().unwrap().tipo, Bloco::Se) {
                        return Err(falha_modelo(origem, linha, "{% senão %} fora de um {% se %}.".into(), None));
                    }
                    let topo = pilha.last_mut().unwrap();
                    topo.entao = std::mem::take(&mut topo.nos);
                    topo.tipo = Bloco::Senao;
                }
                "para" => {
                    let Some((n1, n2, cam)) = casar_para(&comando) else {
                        return Err(falha_modelo(
                            origem,
                            linha,
                            format!("forma inválida: '{}'.", comando),
                            Some("Use: {% para cada item em lista %}"),
                        ));
                    };
                    validar(&cam, origem, linha)?;
                    pilha.push(Aberto {
                        tipo: Bloco::Para,
                        nos: Vec::new(),
                        no: Some(No::Para { nome: n1, nome2: n2, caminho: cam, corpo: Vec::new(), linha }),
                        linha,
                        entao: Vec::new(),
                    });
                }
                "fim" => {
                    if pilha.len() == 1 {
                        return Err(falha_modelo(origem, linha, "{% fim %} sem bloco aberto.".into(), None));
                    }
                    let a = pilha.pop().unwrap();
                    let no = match (a.tipo, a.no) {
                        (Bloco::Se, Some(No::Se { caminho, negado, linha, .. })) => No::Se { caminho, negado, entao: a.nos, senao: Vec::new(), linha },
                        (Bloco::Senao, Some(No::Se { caminho, negado, linha, .. })) => No::Se { caminho, negado, entao: a.entao, senao: a.nos, linha },
                        (Bloco::Para, Some(No::Para { nome, nome2, caminho, linha, .. })) => No::Para { nome, nome2, caminho, corpo: a.nos, linha },
                        _ => return Err(Falha::Interna("modelo inconsistente".into())),
                    };
                    pilha.last_mut().unwrap().nos.push(no);
                }
                "inclua" | "inclui" => {
                    let Some(arquivo) = casar_inclua(&comando) else {
                        return Err(falha_modelo(
                            origem,
                            linha,
                            format!("forma inválida: '{}'.", comando),
                            Some("{% inclua \"cabecalho.html\" %}"),
                        ));
                    };
                    pilha.last_mut().unwrap().nos.push(No::Inclua { arquivo, linha });
                }
                _ => {
                    return Err(falha_modelo(
                        origem,
                        linha,
                        format!("comando desconhecido '{}'.", chave),
                        Some("Comandos: se, senão, para cada, fim, inclua."),
                    ));
                }
            }
        }
    }
    if pilha.len() > 1 {
        let a = pilha.last().unwrap();
        let tipo = match a.tipo {
            Bloco::Se => "se",
            Bloco::Senao => "senão",
            Bloco::Para => "para",
            Bloco::Raiz => "raiz",
        };
        return Err(falha_modelo(origem, a.linha, format!("o bloco '{}' não foi fechado com {{% fim %}}.", tipo), None));
    }
    let mut raiz = pilha.pop().unwrap().nos;
    if pos < texto.len() {
        raiz.push(No::Texto(texto[pos..].to_string()));
    }
    Ok(raiz)
}

enum Escopo {
    Local(Vec<(String, Valor)>),
    Dados(Valor),
}

fn buscar(vm: &mut Vm, caminho: &str, escopos: &[Escopo], origem: &str, linha: usize) -> Res<Valor> {
    let partes: Vec<&str> = caminho.split('.').collect();
    let mut valor: Option<Valor> = None;
    for e in escopos.iter().rev() {
        match e {
            Escopo::Local(d) => {
                if let Some((_, v)) = d.iter().rev().find(|(k, _)| k == partes[0]) {
                    valor = Some(v.clone());
                    break;
                }
            }
            Escopo::Dados(d) => {
                if matches!(d, Valor::Mapa(_) | Valor::Registro(_)) {
                    match vm.field_get(d, partes[0]) {
                        Ok(v) => {
                            valor = Some(v);
                            break;
                        }
                        Err(Falha::Erro(_)) => continue,
                        Err(f) => return Err(f),
                    }
                }
            }
        }
    }
    let Some(mut valor) = valor else {
        return Err(falha_modelo(origem, linha, format!("'{}' não existe nos dados do modelo.", partes[0]), None));
    };
    for parte in &partes[1..] {
        match vm.field_get(&valor, parte) {
            Ok(v) => valor = v,
            Err(Falha::Erro(e)) => return Err(falha_modelo(origem, linha, format!("em '{}': {}", caminho, e.message), None)),
            Err(f) => return Err(f),
        }
    }
    Ok(valor)
}

struct Renderizador {
    pasta: String,
    profundidade: usize,
}

impl Renderizador {
    fn render(&mut self, vm: &mut Vm, nos: &[No], escopos: &mut Vec<Escopo>, origem: &str, saida: &mut String) -> Res<()> {
        for no in nos {
            match no {
                No::Texto(t) => saida.push_str(t),
                No::Valor { caminho, escapar, linha } => {
                    let v = buscar(vm, caminho, escopos, origem, *linha)?;
                    let t = display(&v)?;
                    if *escapar {
                        saida.push_str(&super::seguranca::escapar_html_texto(&t));
                    } else {
                        saida.push_str(&t);
                    }
                }
                No::Se { caminho, negado, entao, senao, linha } => {
                    let v = buscar(vm, caminho, escopos, origem, *linha)?;
                    let Valor::Bool(b) = v else {
                        return Err(falha_modelo(
                            origem,
                            *linha,
                            format!("a condição '{}' deve ser um booleano, mas é {}.", caminho, artigo_de(&v)),
                            Some("Ex.: passe \"tem_itens\": tamanho(itens) > 0 nos dados."),
                        ));
                    };
                    let ramo = if b != *negado { entao } else { senao };
                    self.render(vm, ramo, escopos, origem, saida)?;
                }
                No::Para { nome, nome2, caminho, corpo, linha } => {
                    let col = buscar(vm, caminho, escopos, origem, *linha)?;
                    let it = match ops::make_iter(&col, nome2.is_some()) {
                        Ok(it) => it,
                        Err(Falha::Erro(e)) => return Err(falha_modelo(origem, *linha, e.message.clone(), None)),
                        Err(f) => return Err(f),
                    };
                    let Valor::Iter(mut it) = it else { unreachable!() };
                    loop {
                        let prox = ops::proximo(&mut it)?;
                        let local = match prox {
                            ops::Proximo::Fim => break,
                            ops::Proximo::Um(v) => vec![(nome.clone(), v)],
                            ops::Proximo::Dois(a, b) => vec![(nome.clone(), a), (nome2.clone().unwrap_or_default(), b)],
                        };
                        escopos.push(Escopo::Local(local));
                        let r = self.render(vm, corpo, escopos, origem, saida);
                        escopos.pop();
                        r?;
                    }
                }
                No::Inclua { arquivo, linha } => self.incluir(vm, arquivo, escopos, origem, *linha, saida)?,
            }
        }
        Ok(())
    }

    fn incluir(&mut self, vm: &mut Vm, caminho: &str, escopos: &mut Vec<Escopo>, origem: &str, linha: usize, saida: &mut String) -> Res<()> {
        if self.profundidade > 20 {
            return Err(falha_modelo(origem, linha, "inclusões demais (um modelo está incluindo a si mesmo?).".into(), None));
        }
        let completo = std::path::Path::new(&self.pasta).join(caminho).to_string_lossy().into_owned();
        let texto = match super::arquivos::ler_texto(&completo) {
            Ok(Ok(t)) => t,
            _ => return Err(falha_modelo(origem, linha, format!("não foi possível abrir \"{}\".", caminho), None)),
        };
        self.profundidade += 1;
        let anterior = std::mem::replace(
            &mut self.pasta,
            std::path::Path::new(&completo).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        );
        let r = compilar(&texto, caminho).and_then(|nos| self.render(vm, &nos, escopos, caminho, saida));
        self.pasta = anterior;
        self.profundidade -= 1;
        r
    }
}

fn dados(fname: &str, d: Option<&Valor>) -> Res<Valor> {
    match d {
        None | Some(Valor::Nulo) => Ok(Valor::mapa_vazio()),
        Some(v @ (Valor::Mapa(_) | Valor::Registro(_))) => Ok(v.clone()),
        Some(v) => Err(erro("G322", format!("Os dados de {}() devem ser um mapa ou um registro, mas são {}.", fname, artigo_de(v)))),
    }
}

fn modelo(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let t = exige_texto("modelo", 1, &a[0])?.clone();
    let nos = compilar(&t.s, "(texto)")?;
    let d = dados("modelo", a.get(1))?;
    let mut saida = String::new();
    let mut r = Renderizador { pasta: vm.base_dir.clone(), profundidade: 0 };
    r.render(vm, &nos, &mut vec![Escopo::Dados(d)], "(texto)", &mut saida)?;
    Ok(Valor::texto(saida))
}

/// Lê um arquivo de modelo e o preenche com os dados (usado também pelo servidor web).
pub fn renderizar_arquivo(vm: &mut Vm, caminho: &str, d: Option<&Valor>) -> Res<String> {
    let completo = vm.resolve_path(caminho);
    let texto = match super::arquivos::ler_texto(&completo) {
        Ok(Ok(t)) => t,
        _ => {
            return Err(erro_s(
                "G313",
                format!("O modelo \"{}\" não foi encontrado.", caminho),
                "Caminhos relativos partem da pasta do programa principal.",
            ))
        }
    };
    let pasta = std::path::Path::new(&completo).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let nos = compilar(&texto, caminho)?;
    let d = dados("renderizar", d)?;
    let mut saida = String::new();
    let mut r = Renderizador { pasta, profundidade: 0 };
    r.render(vm, &nos, &mut vec![Escopo::Dados(d)], caminho, &mut saida)?;
    Ok(saida)
}

fn renderizar(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let c = exige_texto("renderizar", 1, &a[0])?.clone();
    Ok(Valor::texto(renderizar_arquivo(vm, &c.s, a.get(1))?))
}
