//! Diagnósticos da GALO: erros e avisos com código, posição e sugestão.
//!
//! Faixas de códigos:
//!     G0xx  erros léxicos      (caracteres, textos, números)
//!     G1xx  erros sintáticos   (estrutura das instruções)
//!     G2xx  erros semânticos   (nomes, escopos, tipos verificáveis antes da execução)
//!     G3xx  erros de execução  (detectados pela máquina virtual)
//!     G4xx  erros lançados pelo próprio programa (instrução `lance`)
//!     G5xx  erros de arquivo e de bytecode (.galoc)
//!     A2xx  avisos (não impedem a execução)

use crate::nomes::py_splitlines;
use crate::valores::Valor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Lexico,
    Sintatico,
    Semantico,
    Execucao,
    Bytecode,
    Arquivo,
    Aviso,
}

impl Tipo {
    pub fn nome(self) -> &'static str {
        match self {
            Tipo::Lexico => "erro léxico",
            Tipo::Sintatico => "erro sintático",
            Tipo::Semantico => "erro semântico",
            Tipo::Execucao => "erro de execução",
            Tipo::Bytecode => "erro de bytecode",
            Tipo::Arquivo => "erro de arquivo",
            Tipo::Aviso => "aviso",
        }
    }
}

#[derive(Clone)]
pub struct GaloErro {
    pub tipo: Tipo,
    pub code: String,
    pub message: String,
    pub line: Option<i64>,
    pub col: Option<i64>,
    pub length: i64,
    pub suggestion: Option<String>,
    pub file: Option<String>,
    /// Rastro de chamadas (somente erros de execução): (função, linha).
    pub trace: Vec<(String, Option<i64>)>,
    /// O erro decorre de código que terminou cedo demais (o REPL pede mais linhas).
    pub incomplete: bool,
    /// Valor GALO associado (por exemplo, o mapa passado para `lance`).
    pub value: Option<Valor>,
}

impl std::fmt::Debug for GaloErro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}]: {}", self.tipo.nome(), self.code, self.message)
    }
}

impl GaloErro {
    pub fn novo(tipo: Tipo, code: &str, message: impl Into<String>) -> GaloErro {
        GaloErro {
            tipo,
            code: code.to_string(),
            message: message.into(),
            line: None,
            col: None,
            length: 1,
            suggestion: None,
            file: None,
            trace: Vec::new(),
            incomplete: false,
            value: None,
        }
    }

    pub fn execucao(code: &str, message: impl Into<String>) -> GaloErro {
        GaloErro::novo(Tipo::Execucao, code, message)
    }

    pub fn com_sugestao(mut self, s: impl Into<String>) -> GaloErro {
        self.suggestion = Some(s.into());
        self
    }

    pub fn sugestao_opcional(mut self, s: Option<String>) -> GaloErro {
        self.suggestion = s;
        self
    }

    pub fn em(mut self, line: i64, col: i64) -> GaloErro {
        self.line = Some(line);
        self.col = Some(col);
        self
    }

    pub fn comprimento(mut self, n: i64) -> GaloErro {
        self.length = n.max(1);
        self
    }

    pub fn no_arquivo(mut self, f: impl Into<String>) -> GaloErro {
        self.file = Some(f.into());
        self
    }

    pub fn is_warning(&self) -> bool {
        self.tipo == Tipo::Aviso
    }

    pub fn titulo(&self) -> &'static str {
        if self.is_warning() {
            "Aviso GALO"
        } else {
            "Erro GALO"
        }
    }
}

/// Resultado das operações da máquina virtual.
#[derive(Debug)]
pub enum Falha {
    /// Erro da linguagem (pode ser capturado com `tente`).
    Erro(Box<GaloErro>),
    /// `sair(código)`.
    Saida(i32),
    /// Interrompido pelo usuário (Ctrl+C).
    Interrupcao,
    /// Falha da própria implementação (nunca deveria acontecer).
    Interna(String),
}

impl From<GaloErro> for Falha {
    fn from(e: GaloErro) -> Falha {
        Falha::Erro(Box::new(e))
    }
}

pub type Res<T> = Result<T, Falha>;

pub fn erro<T>(code: &str, message: impl Into<String>) -> Res<T> {
    Err(Falha::Erro(Box::new(GaloErro::execucao(code, message))))
}

pub fn erro_s<T>(code: &str, message: impl Into<String>, sugestao: impl Into<String>) -> Res<T> {
    Err(Falha::Erro(Box::new(GaloErro::execucao(code, message).com_sugestao(sugestao))))
}

pub fn falha(code: &str, message: impl Into<String>) -> Falha {
    Falha::Erro(Box::new(GaloErro::execucao(code, message)))
}

pub fn falha_s(code: &str, message: impl Into<String>, sugestao: impl Into<String>) -> Falha {
    Falha::Erro(Box::new(GaloErro::execucao(code, message).com_sugestao(sugestao)))
}

/// O erro que a VM em Python produz quando um cálculo com decimais estoura (OverflowError).
pub fn falha_estouro() -> Falha {
    falha_s("G317", "Número grande demais para ser representado.",
            "Decimais (ponto flutuante) têm limite de aproximadamente 1.8e308.")
}

/// ZeroDivisionError do Python dentro de uma função interna.
pub fn falha_divisao_zero_simples() -> Falha {
    falha("G303", "Divisão por zero.")
}

// ---------------------------------------------------------------------------
// Formatação
// ---------------------------------------------------------------------------

struct Estilo {
    ativo: bool,
}

impl Estilo {
    fn envolver(&self, codigos: &str, texto: &str) -> String {
        if self.ativo {
            format!("\x1b[{}m{}\x1b[0m", codigos, texto)
        } else {
            texto.to_string()
        }
    }
    fn erro(&self, t: &str) -> String {
        self.envolver("1;31", t)
    }
    fn aviso(&self, t: &str) -> String {
        self.envolver("1;33", t)
    }
    fn negrito(&self, t: &str) -> String {
        self.envolver("1", t)
    }
    fn apagado(&self, t: &str) -> String {
        self.envolver("2", t)
    }
    fn marca(&self, t: &str) -> String {
        self.envolver("1;35", t)
    }
}

pub fn usar_cor_stderr() -> bool {
    if std::env::var_os("NO_COLOR").map_or(false, |v| !v.is_empty())
        || std::env::var_os("GALO_SEM_COR").map_or(false, |v| !v.is_empty())
    {
        return false;
    }
    use std::io::IsTerminal;
    std::io::stderr().is_terminal()
}

pub fn usar_cor_stdout() -> bool {
    if std::env::var_os("NO_COLOR").map_or(false, |v| !v.is_empty())
        || std::env::var_os("GALO_SEM_COR").map_or(false, |v| !v.is_empty())
    {
        return false;
    }
    use std::io::IsTerminal;
    std::io::stdout().is_terminal()
}

fn trecho(linhas: &[&str], line: i64, col: Option<i64>, length: i64, estilo: &Estilo) -> Vec<String> {
    if line < 1 || line as usize > linhas.len() {
        return Vec::new();
    }
    let texto = linhas[(line - 1) as usize].trim_end_matches('\n');
    let numero = line.to_string();
    let margem = " ".repeat(numero.chars().count());
    let mut out = vec![estilo.apagado(&format!("  {} | ", numero)) + texto];
    if let Some(col) = col {
        if col >= 1 {
            let chars: Vec<char> = texto.chars().collect();
            let antes = ((col - 1) as usize).min(chars.len());
            let prefixo: String = chars[..antes].iter().map(|&c| if c == '\t' { '\t' } else { ' ' }).collect();
            let disponivel = (chars.len() as i64 - (col - 1)).max(1);
            let n = if ((col - 1) as usize) < chars.len() { length.min(disponivel) } else { length.min(1) };
            let marcas = "^".repeat(n.max(1) as usize);
            out.push(estilo.apagado(&format!("  {} | ", margem)) + &prefixo + &estilo.marca(&marcas));
        }
    }
    out
}

pub fn formatar_rastro(trace: &[(String, Option<i64>)]) -> Vec<String> {
    let (cabeca, cauda) = (6usize, 10usize);
    let mut linhas = vec!["Rastro de chamadas (a mais recente por último):".to_string()];
    let fmt = |e: &(String, Option<i64>)| {
        let onde = if e.0 == "<programa>" { "programa principal".to_string() } else { format!("função {}", e.0) };
        match e.1 {
            Some(l) if l != 0 => format!("  {}, linha {}", onde, l),
            _ => format!("  {}", onde),
        }
    };
    if trace.len() > cabeca + cauda {
        for e in &trace[..cabeca] {
            linhas.push(fmt(e));
        }
        let omitidas = trace.len() - cabeca - cauda;
        linhas.push(format!("  ... {} chamadas omitidas ...", omitidas));
        for e in &trace[trace.len() - cauda..] {
            linhas.push(fmt(e));
        }
    } else {
        for e in trace {
            linhas.push(fmt(e));
        }
    }
    linhas
}

/// Formata um diagnóstico no padrão oficial da GALO.
pub fn formatar(err: &GaloErro, fonte: Option<&str>, cor: bool) -> String {
    let estilo = Estilo { ativo: cor };
    let cabeca = format!("{} [{}] — {}", err.titulo(), err.code, err.tipo.nome());
    let mut out = vec![if err.is_warning() { estilo.aviso(&cabeca) } else { estilo.erro(&cabeca) }];
    if let Some(f) = &err.file {
        if !f.is_empty() {
            out.push(format!("Arquivo: {}", f));
        }
    }
    if let Some(line) = err.line {
        out.push(format!("Linha: {}, coluna: {}", line, err.col.unwrap_or(1)));
        if let Some(src) = fonte {
            let linhas = py_splitlines(src);
            let t = trecho(&linhas, line, err.col, err.length, &estilo);
            if !t.is_empty() {
                out.push(String::new());
                out.extend(t);
            }
        }
    }
    out.push(String::new());
    out.push(err.message.clone());
    if let Some(s) = &err.suggestion {
        if !s.is_empty() {
            out.push(String::new());
            out.push(estilo.negrito("Sugestão:"));
            out.push(s.clone());
        }
    }
    if err.trace.len() > 1 {
        out.push(String::new());
        out.extend(formatar_rastro(&err.trace));
    }
    out.join("\n")
}

/// Formato de uma linha (arquivo:linha:coluna: erro [código]: mensagem), para editores.
pub fn formatar_curto(err: &GaloErro) -> String {
    let arquivo = match &err.file {
        Some(f) if !f.is_empty() => f.as_str(),
        _ => "<entrada>",
    };
    let linha = match err.line {
        Some(l) if l != 0 => l,
        _ => 1,
    };
    let col = match err.col {
        Some(c) if c != 0 => c,
        _ => 1,
    };
    let gravidade = if err.is_warning() { "aviso" } else { "erro" };
    format!("{}:{}:{}: {} [{}]: {}", arquivo, linha, col, gravidade, err.code, err.message)
}

/// Escreve o diagnóstico na saída de erros (como print_diagnostic do Python).
pub fn imprimir(err: &GaloErro, fonte: Option<&str>) {
    use std::io::Write;
    let texto = if std::env::var("GALO_FORMATO").map_or(false, |v| v == "curto") {
        formatar_curto(err) + "\n"
    } else {
        formatar(err, fonte, usar_cor_stderr()) + "\n\n"
    };
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(texto.as_bytes());
    let _ = e.flush();
}
