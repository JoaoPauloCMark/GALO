//! GALO dentro da GALO: compilar e executar outros programas.
//!
//! O servidor compila (compilar_programa) e o navegador executa (executar_programa), isolado
//! num Web Worker, com limite de tempo e de saída.

use super::*;
use crate::erros::GaloErro;

const LIMITE_CODIGO: usize = 200_000;

pub fn registrar(r: &mut Registro) {
    r.f("compilar_programa", "codigo, [nome]", Some("mapa"), Some("compilar_programa(código, [nome])"), "Compila código GALO (um texto) sem executá-lo. Devolve um mapa com ok (booleano), bytecode\n(o programa compilado, em base64, pronto para executar_programa no navegador), erros e avisos\n(listas de mapas com código, tipo, mensagem, sugestão, linha, coluna e texto — a mensagem\ncompleta, como no terminal). O código não pode usar importe: compilar nunca lê arquivos do\nservidor.", compilar_programa);
    r.f("executar_programa", "bytecode, opcoes, ao_concluir", Some("nulo"), Some("executar_programa(bytecode, opções, ao_concluir)"), "Executa um programa compilado por compilar_programa(), isolado da página (num Web Worker:\na página não trava). opções (mapa ou nulo): entradas (lista de textos para leia()),\nlimite_segundos (padrão 5), ao_escrever (função chamada com cada trecho de saída). Ao terminar,\nao_concluir recebe {saída, erro, tempo, interrompido}; erro é nulo ou um mapa com código,\nmensagem, linha, coluna, sugestão e texto. Programas que passam do tempo são interrompidos\n(G330); saída acima de 1 MB também (G331). Só no navegador.", executar_programa);
}

fn opt_int(v: Option<i64>) -> Valor {
    v.map(Valor::Int).unwrap_or(Valor::Nulo)
}

pub fn diagnostico(e: &GaloErro, fonte: Option<&str>) -> Valor {
    Valor::mapa_de(vec![
        ("código", Valor::texto(e.code.clone())),
        ("tipo", Valor::texto(e.tipo.nome())),
        ("gravidade", Valor::texto(if e.is_warning() { "aviso" } else { "erro" })),
        ("mensagem", Valor::texto(e.message.clone())),
        ("sugestão", e.suggestion.clone().map(Valor::texto).unwrap_or(Valor::Nulo)),
        ("linha", opt_int(e.line)),
        ("coluna", opt_int(e.col)),
        ("comprimento", Valor::Int(e.length)),
        ("texto", Valor::texto(crate::erros::formatar(e, fonte, false))),
    ])
}

fn compilar_programa(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let codigo = exige_texto("compilar_programa", 1, &a[0])?.clone();
    let nome_v = a.get(1).cloned().unwrap_or_else(|| Valor::texto("programa.galo"));
    let nome = exige_texto("compilar_programa", 2, &nome_v)?.s.to_string();
    if codigo.n > LIMITE_CODIGO {
        return Err(erro("G322", format!("O código tem {} caracteres; compilar_programa() aceita até {}.", codigo.n, LIMITE_CODIGO)));
    }
    match crate::compilador::compilar_sem_importacoes(&codigo.s, &nome) {
        Ok((programa, avisos)) => {
            let dados = crate::bytecode::dump_module(&programa);
            Ok(Valor::mapa_de(vec![
                ("ok", Valor::Bool(true)),
                ("bytecode", Valor::texto(super::seguranca::b64_codificar(&dados))),
                ("erros", Valor::lista(Vec::new())),
                ("avisos", Valor::lista(avisos.iter().map(|e| diagnostico(e, Some(&codigo.s))).collect())),
            ]))
        }
        Err(f) => {
            if f.aninhamento {
                return Ok(Valor::mapa_de(vec![
                    ("ok", Valor::Bool(false)),
                    ("bytecode", Valor::Nulo),
                    ("erros", Valor::lista(vec![Valor::mapa_de(vec![
                        ("código", Valor::texto("G105")),
                        ("tipo", Valor::texto("erro sintático")),
                        ("gravidade", Valor::texto("erro")),
                        ("mensagem", Valor::texto("O programa tem expressões ou blocos aninhados demais para compilar.")),
                        ("sugestão", Valor::texto("Divida as expressões muito longas em variáveis intermediárias.")),
                        ("linha", Valor::Nulo),
                        ("coluna", Valor::Nulo),
                        ("comprimento", Valor::Int(1)),
                        ("texto", Valor::texto("Erro GALO [G105] — erro sintático\n\nO programa tem expressões ou blocos aninhados demais.")),
                    ])])),
                    ("avisos", Valor::lista(Vec::new())),
                ]));
            }
            let fonte_de = |e: &GaloErro| -> Option<String> {
                if f.fontes.is_empty() {
                    if e.file.as_deref() == Some(nome.as_str()) {
                        return Some(codigo.s.to_string());
                    }
                    return None;
                }
                f.fontes.get(e.file.as_deref().unwrap_or("")).cloned()
            };
            Ok(Valor::mapa_de(vec![
                ("ok", Valor::Bool(false)),
                ("bytecode", Valor::Nulo),
                ("erros", Valor::lista(f.erros.iter().map(|e| diagnostico(e, fonte_de(e).as_deref())).collect())),
                ("avisos", Valor::lista(f.avisos.iter().map(|e| diagnostico(e, fonte_de(e).as_deref())).collect())),
            ]))
        }
    }
}

fn executar_programa(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Err(erro_s(
        "G327",
        "A função executar_programa() só está disponível quando o programa roda no navegador.",
        "No servidor, use compilar_programa() e envie o bytecode para a página.",
    ))
}
