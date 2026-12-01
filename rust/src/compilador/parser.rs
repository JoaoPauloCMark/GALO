//! Analisador sintático da GALO (descida recursiva).

use super::ast::*;
use super::tokens::*;
use crate::erros::{GaloErro, Tipo};
use crate::nomes::canonico;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const COMPARISON_OPS: &[&str] = &["==", "!=", "<", "<=", ">", ">=", "em"];
const ASSIGN_OPS: &[&str] = &["=", "+=", "-=", "*=", "/="];
const EXPR_START: &[&str] = &[NOME, INTEIRO, DECIMAL, TEXTO, "(", "[", "{", "verdadeiro", "falso", "nulo", "função", "-", "+", "não", "eu"];
/// Profundidade máxima de aninhamento (o equivalente ao limite de recursão do Python).
const MAX_PROFUNDIDADE: usize = 400;

fn common_mistake(key: &str) -> Option<&'static str> {
    Some(match key {
        "mostra" | "mostrar" | "imprima" | "imprimir" | "exiba" | "exibir" | "print" | "escreve" => "mostre",
        "defini" | "definir" | "var" | "seja" | "let" => "defina",
        "if" => "se",
        "while" => "enquanto",
        "for" => "para",
        "return" | "retorna" | "retornar" => "retorne",
        "def" | "function" | "func" => "função",
        "break" | "parar" => "pare",
        "try" => "tente",
        "catch" => "capture",
        "throw" => "lance",
        "repete" | "repetir" => "repita",
        "senao" | "else" => "senão",
        "end" => "fim",
        "import" | "importar" | "use" => "importe",
        "class" | "struct" => "registro",
        _ => return None,
    })
}

pub type R<T> = Result<T, GaloErro>;

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
    filename: Option<String>,
    repl: bool,
    nl_ignore: Vec<bool>,
    suspicious: Vec<(Token, String, Token)>,
    prof: usize,
    /// O aninhamento passou do limite (vira o "RecursionError" do Python).
    pub aninhamento_excessivo: bool,
}

impl Parser {
    pub fn novo(tokens: Vec<Token>, filename: Option<&str>, repl: bool) -> Parser {
        Parser {
            toks: tokens,
            i: 0,
            filename: filename.map(|s| s.to_string()),
            repl,
            nl_ignore: vec![false],
            suspicious: Vec::new(),
            prof: 0,
            aninhamento_excessivo: false,
        }
    }

    // ------------------------------------------------------------ tokens

    fn skip(&mut self) {
        if *self.nl_ignore.last().unwrap() {
            while self.toks[self.i].kind == NL {
                self.i += 1;
            }
        }
    }

    fn peek(&mut self) -> Token {
        self.skip();
        self.toks[self.i].clone()
    }

    fn peek_kind(&mut self) -> &'static str {
        self.skip();
        self.toks[self.i].kind
    }

    fn peek_k(&mut self, k: usize) -> Token {
        self.skip();
        if k == 0 {
            return self.toks[self.i].clone();
        }
        let mut j = self.i;
        let ignore = *self.nl_ignore.last().unwrap();
        for _ in 0..k {
            if self.toks[j].kind == EOF {
                return self.toks[j].clone();
            }
            j += 1;
            if ignore {
                while self.toks[j].kind == NL {
                    j += 1;
                }
            }
        }
        self.toks[j].clone()
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek();
        if tok.kind != EOF {
            self.i += 1;
        }
        tok
    }

    fn check(&mut self, kinds: &[&str]) -> bool {
        let k = self.peek_kind();
        kinds.contains(&k)
    }

    fn matches(&mut self, kinds: &[&str]) -> Option<Token> {
        if self.check(kinds) {
            Some(self.advance())
        } else {
            None
        }
    }

    fn is_word(tok: &Token, word: &str) -> bool {
        tok.kind == NOME && tok.key == canonico(word)
    }

    fn skip_newlines_after_operator(&mut self) {
        while self.toks[self.i].kind == NL {
            self.i += 1;
        }
    }

    fn skip_terminators(&mut self) {
        while self.check(&[NL, ";"]) {
            self.advance();
        }
    }

    fn at_terminator(&mut self) -> bool {
        let k = self.peek_kind();
        k == NL || k == ";" || k == EOF || BLOCK_ENDERS.contains(&k)
    }

    // ------------------------------------------------------------ erros

    fn error(&mut self, code: &str, message: impl Into<String>, tok: Option<&Token>, suggestion: Option<String>, length: Option<i64>) -> GaloErro {
        let tok = match tok {
            Some(t) => t.clone(),
            None => self.peek(),
        };
        let mut e = GaloErro::novo(Tipo::Sintatico, code, message);
        e.line = Some(tok.line);
        e.col = Some(tok.col);
        e.length = length.unwrap_or(tok.length).max(1);
        e.suggestion = suggestion;
        e.file = self.filename.clone();
        if tok.kind == EOF {
            e.incomplete = true;
        }
        e
    }

    fn erro_em(&self, code: &str, message: impl Into<String>, line: i64, col: i64, length: i64, suggestion: Option<String>) -> GaloErro {
        let mut e = GaloErro::novo(Tipo::Sintatico, code, message);
        e.line = Some(line);
        e.col = Some(col);
        e.length = length.max(1);
        e.suggestion = suggestion;
        e.file = self.filename.clone();
        e
    }

    fn expect(&mut self, kind: &str, message: &str, suggestion: Option<String>) -> R<Token> {
        let tok = self.peek();
        if tok.kind == kind {
            return Ok(self.advance());
        }
        Err(self.error("G102", format!("{}, mas encontrei {}.", message, tok.describe()), Some(&tok), suggestion, None))
    }

    fn expect_name(&mut self, what: &str, example: &str) -> R<Token> {
        let tok = self.peek();
        if tok.kind == NOME {
            return Ok(self.advance());
        }
        if eh_keyword(tok.kind) {
            return Err(self.error(
                "G102",
                format!("'{}' é uma palavra reservada da GALO e não pode ser usada como {}.", tok.text, what),
                Some(&tok),
                Some(format!("Escolha outro nome. Exemplo: {}", example)),
                None,
            ));
        }
        Err(self.error("G102", format!("Esperava {}, mas encontrei {}.", what, tok.describe()), Some(&tok), Some(format!("Exemplo: {}", example)), None))
    }

    fn entrar(&mut self) -> R<()> {
        self.prof += 1;
        if self.prof > MAX_PROFUNDIDADE {
            self.aninhamento_excessivo = true;
            let t = self.peek();
            return Err(self.error(
                "G105",
                "O programa tem expressões ou blocos aninhados demais para compilar.",
                Some(&t),
                Some("Divida as expressões muito longas em variáveis intermediárias.".into()),
                None,
            ));
        }
        Ok(())
    }

    fn sair(&mut self) {
        self.prof -= 1;
    }

    // ------------------------------------------------------------ programa

    pub fn parse_program(&mut self) -> R<Programa> {
        self.skip_terminators();
        let first = self.peek();
        let mut name = None;
        if first.kind == "programa" {
            self.advance();
            let tok = self.peek();
            if tok.kind != TEXTO {
                return Err(self.error(
                    "G102",
                    format!("Esperava o nome do programa entre aspas depois de 'programa', mas encontrei {}.", tok.describe()),
                    Some(&tok),
                    Some("Exemplo: programa \"Meu Primeiro GALO\"".into()),
                    None,
                ));
            }
            self.advance();
            if tok.partes().iter().any(|p| !matches!(p, Parte::Texto(_))) {
                return Err(self.error("G102", "O nome do programa não pode conter interpolação '{...}'.", Some(&tok), None, None));
            }
            name = Some(tok.partes().iter().map(|p| if let Parte::Texto(s) = p { s.as_str() } else { "" }).collect::<String>());
            self.end_statement()?;
        }
        let stmts = self.parse_statements(&[], None, None)?;
        Ok(Programa {
            line: first.line,
            col: first.col,
            name,
            body: Block::novo(first.line, first.col, stmts),
            ctx: RefCell::new(None),
            global_scope: RefCell::new(None),
        })
    }

    // ------------------------------------------------------------ blocos

    fn parse_statements(&mut self, enders: &[&str], opener: Option<&Token>, construct: Option<&str>) -> R<Vec<Stmt>> {
        let mut stmts = Vec::new();
        self.skip_terminators();
        loop {
            let tok = self.peek();
            if tok.kind == EOF {
                if let Some(o) = opener {
                    return Err(self.unclosed(o, construct.unwrap_or("")));
                }
                break;
            }
            if enders.contains(&tok.kind) {
                break;
            }
            if BLOCK_ENDERS.contains(&tok.kind) {
                return Err(self.misplaced_ender(&tok, opener, construct));
            }
            stmts.push(self.parse_statement()?);
            self.end_statement()?;
            self.skip_terminators();
        }
        Ok(stmts)
    }

    fn parse_block(&mut self, enders: &[&str], opener: &Token, construct: &str) -> R<Block> {
        self.entrar()?;
        let stmts = self.parse_statements(enders, Some(opener), Some(construct))?;
        self.sair();
        Ok(Block::novo(opener.line, opener.col, stmts))
    }

    fn close_block(&mut self, opener: &Token, construct: &str) -> R<Token> {
        let fim = self.expect("fim", &format!("Esperava 'fim' para fechar o bloco '{}' da linha {}", construct, opener.line), None)?;
        if opener.bol && fim.bol && opener.col != fim.col {
            self.suspicious.push((opener.clone(), construct.to_string(), fim.clone()));
        }
        Ok(fim)
    }

    fn unclosed(&self, opener: &Token, construct: &str) -> GaloErro {
        let message = format!("O bloco '{}' iniciado na linha {} não foi fechado com 'fim'.", construct, opener.line);
        let mut suggestion = "Adicione 'fim' ao final do bloco.".to_string();
        for (o, c, f) in &self.suspicious {
            if (o.line, o.col) > (opener.line, opener.col) {
                suggestion.push_str(&format!(
                    "\nProvavelmente falta o 'fim' do bloco '{}' da linha {}: o 'fim' da linha {} está alinhado com outro bloco.",
                    c, o.line, f.line
                ));
                break;
            }
        }
        let mut e = self.erro_em("G103", message, opener.line, opener.col, opener.length, Some(suggestion));
        e.incomplete = true;
        e
    }

    fn misplaced_ender(&mut self, tok: &Token, opener: Option<&Token>, construct: Option<&str>) -> GaloErro {
        let word = tok.kind;
        let Some(opener) = opener else {
            if word == "fim" {
                return self.error(
                    "G104",
                    "Este 'fim' não fecha nenhum bloco.",
                    Some(tok),
                    Some("Remova este 'fim' ou verifique se algum bloco (se, enquanto, função...) foi fechado duas vezes.".into()),
                    None,
                );
            }
            let owner = if word == "senão" { "se" } else { "tente" };
            return self.error("G110", format!("'{}' só pode ser usado dentro de um bloco '{}'.", tok.text, owner), Some(tok), None, None);
        };
        let construct = construct.unwrap_or("");
        if word == "senão" && construct == "se" {
            return self.error(
                "G110",
                format!("O 'se' da linha {} já possui um 'senão' final.", opener.line),
                Some(tok),
                Some("Para testar outra condição, use 'senão se ... então' antes do 'senão' final.".into()),
                None,
            );
        }
        if word == "capture" && construct == "tente" {
            return self.error("G110", format!("O 'tente' da linha {} já possui um 'capture'.", opener.line), Some(tok), None, None);
        }
        self.error(
            "G110",
            format!("Encontrei '{}' dentro do bloco '{}' iniciado na linha {}, que ainda não foi fechado.", tok.text, construct, opener.line),
            Some(tok),
            Some(format!("Feche o bloco '{}' com 'fim' antes de '{}'.", construct, tok.text)),
            None,
        )
    }

    fn end_statement(&mut self) -> R<()> {
        let tok = self.peek();
        if tok.kind == NL || tok.kind == ";" {
            self.advance();
            return Ok(());
        }
        if BLOCK_ENDERS.contains(&tok.kind) || tok.kind == EOF {
            return Ok(());
        }
        if tok.kind == "=" {
            return Err(self.error(
                "G109",
                "O símbolo '=' serve para atribuir valores. Para comparar, use '=='.",
                Some(&tok),
                Some("Exemplo de comparação: se x == 5 então".into()),
                None,
            ));
        }
        if STATEMENT_KEYWORDS.contains(&tok.kind) {
            return Err(self.error(
                "G101",
                format!("Esperava o fim da instrução, mas encontrei {}.", tok.describe()),
                Some(&tok),
                Some("Coloque cada instrução em sua própria linha (ou separe-as com ';').".into()),
                None,
            ));
        }
        if EXPR_START.contains(&tok.kind) {
            return Err(self.error(
                "G101",
                format!("Esperava o fim da instrução, mas encontrei {}.", tok.describe()),
                Some(&tok),
                Some("Talvez falte um operador (+, -, *, /), uma vírgula entre valores ou uma quebra de linha.".into()),
                None,
            ));
        }
        Err(self.error("G101", format!("Esperava o fim da instrução, mas encontrei {}.", tok.describe()), Some(&tok), None, None))
    }

    // ------------------------------------------------------------ instruções

    fn parse_statement(&mut self) -> R<Stmt> {
        self.entrar()?;
        let r = self.parse_statement_interno();
        self.sair();
        r
    }

    fn parse_statement_interno(&mut self) -> R<Stmt> {
        let tok = self.peek();
        let k = tok.kind;
        match k {
            "defina" | "constante" => return self.parse_defina(),
            "importe" => return self.parse_importe(),
            "registro" => return self.parse_registro(),
            "função" if self.peek_k(1).kind == NOME => {
                let f = self.parse_funcao_decl()?;
                return Ok(Stmt { line: f.line, col: f.col, k: StmtK::DefFuncao(f) });
            }
            "se" => return self.parse_se(),
            "enquanto" => return self.parse_enquanto(),
            "repita" => return self.parse_repita(),
            "para" => return self.parse_para(),
            "tente" => return self.parse_tente(),
            "mostre" => return self.parse_mostre(),
            "retorne" => {
                self.advance();
                let value = if self.at_terminator() { None } else { Some(self.parse_expression()?) };
                return Ok(Stmt { line: tok.line, col: tok.col, k: StmtK::Retorne(value) });
            }
            "pare" => {
                self.advance();
                return Ok(Stmt { line: tok.line, col: tok.col, k: StmtK::Pare });
            }
            "continue" => {
                self.advance();
                return Ok(Stmt { line: tok.line, col: tok.col, k: StmtK::Continue });
            }
            "lance" => {
                self.advance();
                if self.at_terminator() {
                    return Err(self.error("G105", "Esperava o erro a ser lançado depois de 'lance'.", None, Some("Exemplo: lance \"Valor inválido\"".into()), None));
                }
                let v = self.parse_expression()?;
                return Ok(Stmt { line: tok.line, col: tok.col, k: StmtK::Lance(v) });
            }
            "programa" => {
                return Err(self.error("G111", "A instrução 'programa' só pode aparecer na primeira linha do arquivo.", Some(&tok), None, None));
            }
            "retorna" => {
                return Err(self.error(
                    "G112",
                    "'retorna' indica o tipo de retorno no cabeçalho de uma função.",
                    Some(&tok),
                    Some("Para devolver um valor de dentro da função, use 'retorne': retorne resultado".into()),
                    None,
                ));
            }
            "então" | "faça" | "como" | "em" => {
                return Err(self.error(
                    "G101",
                    format!("A palavra '{}' está fora de lugar: ela não pode iniciar uma instrução.", tok.text),
                    Some(&tok),
                    None,
                    None,
                ));
            }
            _ => {}
        }
        self.parse_expr_statement()
    }

    fn parse_defina(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let constant = kw.kind == "constante";
        let what = if constant { "nome da constante" } else { "nome da variável" };
        let name = self.expect_name(what, &format!("{} idade como 22", kw.text))?;
        let mut typ = None;
        let p0 = self.peek();
        let p1 = self.peek_k(1);
        if Self::is_word(&p0, "do") && Self::is_word(&p1, "tipo") {
            self.advance();
            self.advance();
            typ = Some(self.parse_type()?);
        }
        if !self.check(&["como"]) {
            let t = self.peek();
            if t.kind == "=" {
                return Err(self.error("G102", "Em GALO, a declaração usa 'como' em vez de '='.", Some(&t), Some(format!("{} {} como ...", kw.text, name.text)), None));
            }
            if t.kind == NL || t.kind == EOF || t.kind == ";" {
                return Err(self.error(
                    "G102",
                    format!("A {} '{}' precisa de um valor inicial.", if constant { "constante" } else { "variável" }, name.text),
                    Some(&t),
                    Some(format!("{} {} como nulo", kw.text, name.text)),
                    None,
                ));
            }
            if t.kind == ":" {
                return Err(self.error("G102", "Para indicar o tipo, use 'do tipo'.", Some(&t), Some(format!("{} {} do tipo inteiro como 0", kw.text, name.text)), None));
            }
            self.expect("como", &format!("Esperava 'como' depois de '{}'", name.text), Some(format!("{} {} como 0", kw.text, name.text)))?;
        }
        self.advance();
        let value = self.parse_expression()?;
        Ok(Stmt {
            line: kw.line,
            col: kw.col,
            k: StmtK::Defina(Defina {
                name: name.text.clone(),
                key: name.key.clone(),
                typ,
                value,
                constant,
                name_line: name.line,
                name_col: name.col,
                sym: RefCell::new(None),
                spec: RefCell::new(None),
            }),
        })
    }

    fn parse_type(&mut self) -> R<TypeAnnot> {
        let first = self.peek();
        let mut names = Vec::new();
        let mut keys = Vec::new();
        loop {
            let t = self.advance();
            if t.kind == NOME {
                names.push(t.text.clone());
                keys.push(t.key.clone());
            } else if t.kind == "nulo" || t.kind == "função" {
                names.push(t.text.clone());
                keys.push(canonico(t.kind));
            } else {
                return Err(self.error(
                    "G102",
                    format!("Esperava um nome de tipo, mas encontrei {}.", t.describe()),
                    Some(&t),
                    Some("Tipos disponíveis: inteiro, decimal, número, texto, booleano, lista, mapa, função, nulo, qualquer.".into()),
                    None,
                ));
            }
            if self.matches(&["ou"]).is_none() {
                break;
            }
        }
        Ok(TypeAnnot { line: first.line, col: first.col, names, keys })
    }

    fn parse_params(&mut self) -> R<Vec<Rc<Param>>> {
        self.expect("(", "Esperava '(' com os parâmetros da função", Some("Exemplo: função somar(a, b) — use () quando não houver parâmetros.".into()))?;
        self.nl_ignore.push(true);
        let mut params = Vec::new();
        while !self.check(&[")"]) {
            params.push(Rc::new(self.parse_param("o nome de um parâmetro", "função somar(a como número, b como número = 0)")?));
            if self.matches(&[","]).is_none() {
                break;
            }
        }
        if !self.check(&[")"]) {
            let t = self.peek();
            let hint = if t.kind == NOME { Some("Separe os parâmetros com vírgulas.".to_string()) } else { None };
            return Err(self.error("G102", format!("Esperava ')' para fechar a lista de parâmetros, mas encontrei {}.", t.describe()), Some(&t), hint, None));
        }
        self.advance();
        self.nl_ignore.pop();
        Ok(params)
    }

    fn parece_tipo_de_retorno(&mut self, mut k: usize) -> bool {
        loop {
            let tok = self.peek_k(k);
            if !(tok.kind == "nulo" || tok.kind == "função" || (tok.kind == NOME && super::tipos::eh_nome_de_tipo(&tok.key))) {
                return false;
            }
            let prox = self.peek_k(k + 1);
            if prox.kind != "ou" {
                return prox.kind == NL || prox.kind == EOF || prox.kind == ";";
            }
            k += 2;
        }
    }

    fn parse_param(&mut self, what: &str, example: &str) -> R<Param> {
        let t = self.expect_name(what, example)?;
        let mut ptype = None;
        if self.matches(&["como"]).is_some() {
            ptype = Some(self.parse_type()?);
        }
        let mut default = None;
        if self.matches(&["="]).is_some() {
            self.skip_newlines_after_operator();
            default = Some(self.parse_expression()?);
        }
        Ok(Param {
            line: t.line,
            col: t.col,
            name: t.text.clone(),
            key: t.key.clone(),
            typ: ptype,
            default,
            sym: RefCell::new(None),
            spec: RefCell::new(None),
        })
    }

    fn plain_text(&mut self, tok: &Token, what: &str) -> R<String> {
        if tok.partes().iter().any(|p| !matches!(p, Parte::Texto(_))) {
            return Err(self.error("G102", format!("{} não pode conter interpolação '{{...}}'.", crate::nomes::py_capitalize(what)), Some(tok), None, None));
        }
        Ok(tok.partes().iter().map(|p| if let Parte::Texto(s) = p { s.as_str() } else { "" }).collect())
    }

    fn parse_importe(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let tok = self.peek();
        if tok.kind == TEXTO {
            self.advance();
            let path = self.plain_text(&tok, "o caminho do módulo")?;
            if !self.check(&["como"]) {
                let ultimo = path.rsplit('/').next().unwrap_or("");
                let mut stem = ultimo.strip_suffix(".galo").unwrap_or(ultimo).to_string();
                if stem.is_empty() {
                    stem = "modulo".into();
                }
                let p = self.peek();
                return Err(self.error(
                    "G102",
                    format!("Esperava 'como' e um nome para o módulo, mas encontrei {}.", p.describe()),
                    None,
                    Some(format!("importe \"{}\" como {}", path, canonico(&stem))),
                    None,
                ));
            }
            self.advance();
            let n = self.expect_name("o nome do módulo", "importe \"util.galo\" como util")?;
            return Ok(Stmt {
                line: kw.line,
                col: kw.col,
                k: StmtK::Importe(Importe {
                    path,
                    alias: Some(VarDecl::novo(n.line, n.col, &n.text, &n.key)),
                    names: Vec::new(),
                    processed: Cell::new(false),
                    module_index: Cell::new(-1),
                }),
            });
        }
        let mut names = Vec::new();
        loop {
            let n = self.expect_name(
                "o nome a importar ou o caminho do arquivo entre aspas",
                "importe \"util.galo\" como util   ou   importe somar, media de \"util.galo\"",
            )?;
            names.push(VarDecl::novo(n.line, n.col, &n.text, &n.key));
            if self.matches(&[","]).is_none() {
                break;
            }
        }
        let t = self.peek();
        if !Self::is_word(&t, "de") {
            let lista: Vec<String> = names.iter().map(|v| v.name.clone()).collect();
            return Err(self.error(
                "G102",
                format!("Esperava 'de' e o caminho do arquivo, mas encontrei {}.", t.describe()),
                Some(&t),
                Some(format!("importe {} de \"arquivo.galo\"", lista.join(", "))),
                None,
            ));
        }
        self.advance();
        let t = self.peek();
        if t.kind != TEXTO {
            return Err(self.error(
                "G102",
                format!("Esperava o caminho do arquivo entre aspas, mas encontrei {}.", t.describe()),
                Some(&t),
                Some("importe somar de \"util.galo\"".into()),
                None,
            ));
        }
        self.advance();
        let path = self.plain_text(&t, "o caminho do módulo")?;
        Ok(Stmt {
            line: kw.line,
            col: kw.col,
            k: StmtK::Importe(Importe { path, alias: None, names, processed: Cell::new(false), module_index: Cell::new(-1) }),
        })
    }

    fn parse_registro(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let name = self.expect_name("o nome do registro", "registro Pessoa")?;
        let novo = |fields: Vec<Rc<Param>>, methods: Vec<Rc<Funcao>>| Stmt {
            line: kw.line,
            col: kw.col,
            k: StmtK::DefRegistro(Rc::new(DefRegistro {
                line: kw.line,
                col: kw.col,
                name: name.text.clone(),
                key: name.key.clone(),
                fields,
                methods,
                name_line: name.line,
                name_col: name.col,
                sym: RefCell::new(None),
                ctor_ctx: RefCell::new(None),
                ctor_scope: RefCell::new(None),
            })),
        };
        if self.check(&["("]) {
            let fields = self.parse_params()?;
            return Ok(novo(fields, Vec::new()));
        }
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        self.skip_terminators();
        loop {
            let tok = self.peek();
            if tok.kind == EOF {
                return Err(self.unclosed(&kw, "registro"));
            }
            if tok.kind == "fim" {
                break;
            }
            if tok.kind == "função" {
                if self.peek_k(1).kind != NOME {
                    return Err(self.error("G102", "Um método precisa de um nome: função nome(...).", Some(&tok), None, None));
                }
                methods.push(self.parse_funcao_decl()?);
            } else if tok.kind == NOME {
                fields.push(Rc::new(self.parse_param("o nome do campo", "nome como texto")?));
            } else {
                return Err(self.error(
                    "G102",
                    format!("Dentro de um registro, esperava um campo ou um método, mas encontrei {}.", tok.describe()),
                    Some(&tok),
                    Some("registro Pessoa\n    nome como texto\n    idade como inteiro = 0\n    função apresentar()\n        mostre eu.nome\n    fim\nfim".into()),
                    None,
                ));
            }
            self.end_statement()?;
            self.skip_terminators();
        }
        self.close_block(&kw, "registro")?;
        Ok(novo(fields, methods))
    }

    fn parse_funcao_decl(&mut self) -> R<Rc<Funcao>> {
        let kw = self.advance();
        let name = self.advance();
        let params = self.parse_params()?;
        let mut ret = None;
        if self.matches(&["retorna"]).is_some() {
            ret = Some(self.parse_type()?);
        } else if self.check(&["retorne"]) && self.parece_tipo_de_retorno(1) {
            let p = self.peek();
            return Err(self.error(
                "G112",
                "No cabeçalho da função, o tipo de retorno é indicado com 'retorna'.",
                Some(&p),
                Some(format!("função {}(...) retorna inteiro", name.text)),
                None,
            ));
        }
        let body = self.parse_block(&["fim"], &kw, "função")?;
        self.close_block(&kw, "função")?;
        Ok(Rc::new(Funcao {
            line: kw.line,
            col: kw.col,
            name: RefCell::new(name.text.clone()),
            key: name.key.clone(),
            params: RefCell::new(params),
            ret,
            body,
            name_line: name.line,
            name_col: name.col,
            anonima: false,
            param_specs: RefCell::new(Vec::new()),
            ret_spec: RefCell::new(None),
            ctx: RefCell::new(None),
            sym: RefCell::new(None),
        }))
    }

    fn expect_after_condition(&mut self, word: &str, construct: &str) -> R<()> {
        let tok = self.peek();
        if tok.kind == word {
            self.advance();
            return Ok(());
        }
        if word == "então" && tok.kind == "faça" {
            return Err(self.error(
                "G102",
                "No 'se', use 'então' depois da condição ('faça' é usado nos laços).",
                Some(&tok),
                Some("se idade >= 18 então".into()),
                None,
            ));
        }
        if word == "faça" && tok.kind == "então" {
            return Err(self.error(
                "G102",
                format!("No '{}', use 'faça' depois da condição ('então' é usado no 'se').", construct),
                Some(&tok),
                Some("enquanto contador <= 10 faça".into()),
                None,
            ));
        }
        if tok.kind == "=" {
            return Err(self.error(
                "G109",
                "Para comparar valores use '=='. O símbolo '=' serve apenas para atribuir.",
                Some(&tok),
                Some(format!("{} x == 5 {}", construct, word)),
                None,
            ));
        }
        let example = match construct {
            "se" => "se idade >= 18 então".to_string(),
            "para cada" => "para cada item em lista faça".to_string(),
            "para" => "para i de 1 até 10 faça".to_string(),
            "enquanto" => "enquanto contador <= 10 faça".to_string(),
            _ => format!("{} ... {}", construct, word),
        };
        Err(self.error(
            "G102",
            format!("Esperava '{}' depois da condição do '{}', mas encontrei {}.", word, construct, tok.describe()),
            Some(&tok),
            Some(example),
            None,
        ))
    }

    fn parse_se(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let cond = self.parse_expression()?;
        self.expect_after_condition("então", "se")?;
        let mut branches = vec![(cond, self.parse_block(&["senão", "fim"], &kw, "se")?)];
        let mut else_block = None;
        while self.check(&["senão"]) {
            self.advance();
            if self.check(&["se"]) {
                self.advance();
                let c = self.parse_expression()?;
                self.expect_after_condition("então", "se")?;
                let b = self.parse_block(&["senão", "fim"], &kw, "se")?;
                branches.push((c, b));
            } else {
                else_block = Some(self.parse_block(&["fim"], &kw, "se")?);
                break;
            }
        }
        self.close_block(&kw, "se")?;
        Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::Se { branches, else_block } })
    }

    fn parse_enquanto(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let cond = self.parse_expression()?;
        self.expect_after_condition("faça", "enquanto")?;
        let body = self.parse_block(&["fim"], &kw, "enquanto")?;
        self.close_block(&kw, "enquanto")?;
        Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::Enquanto { cond, body } })
    }

    fn parse_repita(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let count = self.parse_expression()?;
        let tok = self.peek();
        if !Self::is_word(&tok, "vezes") {
            return Err(self.error(
                "G102",
                format!("Esperava 'vezes' depois da quantidade de repetições, mas encontrei {}.", tok.describe()),
                Some(&tok),
                Some("repita 3 vezes".into()),
                None,
            ));
        }
        self.advance();
        let body = self.parse_block(&["fim"], &kw, "repita")?;
        self.close_block(&kw, "repita")?;
        Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::Repita { count, body } })
    }

    fn parse_para(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let tok = self.peek();
        if Self::is_word(&tok, "cada") && self.peek_k(1).kind == NOME {
            self.advance();
            let n1 = self.expect_name("o nome da variável do laço", "para cada item em lista faça")?;
            let v1 = VarDecl::novo(n1.line, n1.col, &n1.text, &n1.key);
            let mut v2 = None;
            if self.matches(&[","]).is_some() {
                let n2 = self.expect_name("o nome da segunda variável do laço", "para cada chave, valor em mapa faça")?;
                v2 = Some(VarDecl::novo(n2.line, n2.col, &n2.text, &n2.key));
            }
            self.expect("em", "Esperava 'em' depois da variável do 'para cada'", Some("para cada item em lista faça".into()))?;
            let iterable = self.parse_expression()?;
            self.expect_after_condition("faça", "para cada")?;
            let body = self.parse_block(&["fim"], &kw, "para")?;
            self.close_block(&kw, "para")?;
            return Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::ParaCada { var1: v1, var2: v2, iterable, body } });
        }
        if tok.kind != NOME {
            return Err(self.error(
                "G102",
                format!("Esperava 'cada' ou o nome da variável do laço depois de 'para', mas encontrei {}.", tok.describe()),
                Some(&tok),
                Some("para i de 1 até 10 faça   ou   para cada item em lista faça".into()),
                None,
            ));
        }
        let n = self.advance();
        let var = VarDecl::novo(n.line, n.col, &n.text, &n.key);
        let t = self.peek();
        if !Self::is_word(&t, "de") {
            if t.kind == "em" {
                return Err(self.error("G102", "Para percorrer uma coleção, use 'para cada'.", Some(&t), Some(format!("para cada {} em ... faça", n.text)), None));
            }
            return Err(self.error(
                "G102",
                format!("Esperava 'de' depois de '{}', mas encontrei {}.", n.text, t.describe()),
                Some(&t),
                Some(format!("para {} de 1 até 10 faça", n.text)),
                None,
            ));
        }
        self.advance();
        let start = self.parse_expression()?;
        let t = self.peek();
        if !Self::is_word(&t, "até") {
            return Err(self.error(
                "G102",
                format!("Esperava 'até' depois do valor inicial, mas encontrei {}.", t.describe()),
                Some(&t),
                Some(format!("para {} de 1 até 10 faça", n.text)),
                None,
            ));
        }
        self.advance();
        let end = self.parse_expression()?;
        let mut step = None;
        let p = self.peek();
        if Self::is_word(&p, "passo") {
            self.advance();
            step = Some(self.parse_expression()?);
        }
        self.expect_after_condition("faça", "para")?;
        let body = self.parse_block(&["fim"], &kw, "para")?;
        self.close_block(&kw, "para")?;
        Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::ParaIntervalo { var, start, end, step, body } })
    }

    fn parse_tente(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let body = self.parse_block(&["capture", "fim"], &kw, "tente")?;
        if self.check(&["fim"]) {
            let p = self.peek();
            return Err(self.error(
                "G102",
                "O bloco 'tente' precisa de uma parte 'capture' antes do 'fim'.",
                Some(&p),
                Some("tente\n    ...\ncapture erro\n    mostre erro.mensagem\nfim".into()),
                None,
            ));
        }
        self.advance();
        let mut err_var = None;
        let t = self.peek();
        if t.kind == NOME {
            self.advance();
            err_var = Some(VarDecl::novo(t.line, t.col, &t.text, &t.key));
        } else if eh_keyword(t.kind)
            && !STATEMENT_KEYWORDS.contains(&t.kind)
            && !BLOCK_ENDERS.contains(&t.kind)
            && !["verdadeiro", "falso", "nulo"].contains(&t.kind)
        {
            return Err(self.error(
                "G102",
                format!("'{}' é uma palavra reservada da GALO e não pode ser o nome da variável do erro.", t.text),
                Some(&t),
                Some("Escolha outro nome, por exemplo: capture erro".into()),
                None,
            ));
        }
        let handler = self.parse_block(&["fim"], &kw, "tente")?;
        self.close_block(&kw, "tente")?;
        Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::Tente { body, err_var, handler } })
    }

    fn parse_mostre(&mut self) -> R<Stmt> {
        let kw = self.advance();
        let mut values = Vec::new();
        if !self.at_terminator() {
            values.push(self.parse_expression()?);
            while self.matches(&[","]).is_some() {
                values.push(self.parse_expression()?);
            }
            let p = self.peek();
            if EXPR_START.contains(&p.kind) {
                return Err(self.error(
                    "G101",
                    format!("Esperava o fim da instrução, mas encontrei {}.", p.describe()),
                    None,
                    Some("Para mostrar vários valores, separe-os com vírgulas: mostre \"Total:\", total".into()),
                    None,
                ));
            }
        }
        Ok(Stmt { line: kw.line, col: kw.col, k: StmtK::Mostre(values) })
    }

    fn parse_expr_statement(&mut self) -> R<Stmt> {
        let start = self.peek();
        let expr = self.parse_expression()?;
        if self.check(ASSIGN_OPS) {
            let op = self.advance();
            if !matches!(expr.k, ExprK::Nome(_) | ExprK::Indice { .. } | ExprK::Campo(_)) {
                return Err(self.error(
                    "G108",
                    "Não é possível atribuir um valor a esta expressão.",
                    Some(&op),
                    Some("O lado esquerdo do '=' deve ser uma variável (x = 1), uma posição de lista (lista[1] = 2) ou um campo de mapa (pessoa.nome = \"Ana\").".into()),
                    None,
                ));
            }
            self.skip_newlines_after_operator();
            let value = self.parse_expression()?;
            return Ok(Stmt {
                line: op.line,
                col: op.col,
                k: StmtK::Atribuicao(Atribuicao { target: expr, op: op.kind.to_string(), value, spec: RefCell::new(None) }),
            });
        }
        if matches!(expr.k, ExprK::Chamada { .. }) || self.repl {
            return Ok(Stmt { line: start.line, col: start.col, k: StmtK::ExprStmt { expr, repl_print: Cell::new(false) } });
        }
        let nxt = self.peek();
        if let ExprK::Nome(n) = &expr.k {
            let suggestion = Self::keyword_suggestion(&n.key);
            if let Some(s) = suggestion {
                if !(nxt.kind == NL || nxt.kind == ";" || nxt.kind == EOF) || s == "pare" || s == "continue" {
                    return Err(self.erro_em(
                        "G106",
                        format!("Comando desconhecido: '{}'.", n.name),
                        expr.line,
                        expr.col,
                        n.length,
                        Some(format!("Você quis dizer '{}'?", s)),
                    ));
                }
            }
            if EXPR_START.contains(&nxt.kind) {
                return Err(self.error(
                    "G101",
                    format!("Instrução inválida: depois de '{}' veio {}.", n.name, nxt.describe()),
                    Some(&nxt),
                    Some(format!("Se '{}' é uma função, chame-a com parênteses: {}(...)", n.name, n.name)),
                    None,
                ));
            }
            if nxt.kind == NL || nxt.kind == ";" || nxt.kind == EOF || BLOCK_ENDERS.contains(&nxt.kind) {
                return Err(self.erro_em(
                    "G107",
                    format!("A linha contém apenas o nome '{}', o que não faz nada.", n.name),
                    expr.line,
                    expr.col,
                    n.length,
                    Some(format!("Para mostrar o valor, use: mostre {}\nSe for uma função, chame-a com parênteses: {}()", n.name, n.name)),
                ));
            }
            return Err(self.error("G101", format!("Esperava o fim da instrução, mas encontrei {}.", nxt.describe()), Some(&nxt), None, None));
        }
        if let ExprK::Comparacao { ops, .. } = &expr.k {
            if ops.len() == 1 && ops[0] == "==" {
                return Err(self.erro_em(
                    "G107",
                    "Esta comparação é calculada, mas o resultado não é usado.",
                    expr.line,
                    expr.col,
                    1,
                    Some("Para atribuir um valor, use um único '=': x = 5".into()),
                ));
            }
        }
        if nxt.kind == NL || nxt.kind == ";" || nxt.kind == EOF || BLOCK_ENDERS.contains(&nxt.kind) {
            return Err(self.erro_em(
                "G107",
                "Esta expressão é calculada, mas o resultado não é usado.",
                expr.line,
                expr.col,
                1,
                Some("Para mostrar o resultado, use: mostre <expressão>".into()),
            ));
        }
        Err(self.error("G101", format!("Esperava o fim da instrução, mas encontrei {}.", nxt.describe()), Some(&nxt), None, None))
    }

    fn keyword_suggestion(key: &str) -> Option<String> {
        if let Some(m) = common_mistake(key) {
            return Some(m.to_string());
        }
        let opcoes: Vec<String> = STATEMENT_KEYWORDS.iter().map(|k| canonico(k)).collect();
        let found = crate::difflib::get_close_matches(key, &opcoes, 1, 0.75);
        let f = found.first()?;
        let idx = opcoes.iter().position(|o| o == f)?;
        Some(STATEMENT_KEYWORDS[idx].to_string())
    }

    // ------------------------------------------------------------ expressões

    pub fn parse_expression(&mut self) -> R<Expr> {
        self.entrar()?;
        let r = self.parse_or();
        self.sair();
        r
    }

    fn parse_or(&mut self) -> R<Expr> {
        let mut left = self.parse_and()?;
        while self.check(&["ou"]) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            let right = self.parse_and()?;
            left = Expr::novo(op.line, op.col, ExprK::Logico { op: "ou".into(), left: Box::new(left), right: Box::new(right) });
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> R<Expr> {
        let mut left = self.parse_not()?;
        while self.check(&["e"]) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            let right = self.parse_not()?;
            left = Expr::novo(op.line, op.col, ExprK::Logico { op: "e".into(), left: Box::new(left), right: Box::new(right) });
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> R<Expr> {
        if self.check(&["não"]) {
            let op = self.advance();
            self.entrar()?;
            let operand = self.parse_not();
            self.sair();
            return Ok(Expr::novo(op.line, op.col, ExprK::Unario { op: "não".into(), operand: Box::new(operand?) }));
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> R<Expr> {
        let first = self.parse_coalesce()?;
        let mut ops = Vec::new();
        let mut operands = vec![first];
        let mut positions = Vec::new();
        while self.check(COMPARISON_OPS) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            ops.push(op.kind.to_string());
            positions.push((op.line, op.col));
            operands.push(self.parse_coalesce()?);
        }
        if ops.is_empty() {
            return Ok(operands.pop().unwrap());
        }
        Ok(Expr::novo(positions[0].0, positions[0].1, ExprK::Comparacao { ops, operands, op_positions: positions }))
    }

    /// a ?? b ?? c  ==  a ?? (b ?? c); mais forte que as comparações, mais fraco que + e -.
    fn parse_coalesce(&mut self) -> R<Expr> {
        let first = self.parse_additive()?;
        if !self.check(&["??"]) {
            return Ok(first);
        }
        let mut operands = vec![first];
        let mut positions = Vec::new();
        while self.check(&["??"]) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            positions.push((op.line, op.col));
            operands.push(self.parse_additive()?);
        }
        let mut result = operands.pop().unwrap();
        while let Some(left) = operands.pop() {
            let (l, c) = positions.pop().unwrap();
            result = Expr::novo(l, c, ExprK::SeNulo { left: Box::new(left), right: Box::new(result) });
        }
        Ok(result)
    }

    fn parse_additive(&mut self) -> R<Expr> {
        let mut left = self.parse_multiplicative()?;
        while self.check(&["+", "-"]) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            let right = self.parse_multiplicative()?;
            left = Expr::novo(op.line, op.col, ExprK::Binario { op: op.kind.to_string(), left: Box::new(left), right: Box::new(right) });
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> R<Expr> {
        let mut left = self.parse_unary()?;
        while self.check(&["*", "/", "//", "%"]) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            let right = self.parse_unary()?;
            left = Expr::novo(op.line, op.col, ExprK::Binario { op: op.kind.to_string(), left: Box::new(left), right: Box::new(right) });
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> R<Expr> {
        if self.check(&["-", "+"]) {
            let op = self.advance();
            self.entrar()?;
            let operand = self.parse_unary();
            self.sair();
            let operand = operand?;
            if let ExprK::Literal(l) = &operand.k {
                match l {
                    Lit::Int(i) => {
                        let v = if op.kind == "-" { -i.clone() } else { i.clone() };
                        return Ok(Expr::novo(op.line, op.col, ExprK::Literal(Lit::Int(v))));
                    }
                    Lit::Dec(x) => {
                        let v = if op.kind == "-" { -*x } else { *x };
                        return Ok(Expr::novo(op.line, op.col, ExprK::Literal(Lit::Dec(v))));
                    }
                    _ => {}
                }
            }
            return Ok(Expr::novo(op.line, op.col, ExprK::Unario { op: op.kind.to_string(), operand: Box::new(operand) }));
        }
        self.parse_power()
    }

    fn parse_power(&mut self) -> R<Expr> {
        let base = self.parse_postfix()?;
        if self.check(&["^"]) {
            let op = self.advance();
            self.skip_newlines_after_operator();
            self.entrar()?;
            let exponent = self.parse_unary();
            self.sair();
            return Ok(Expr::novo(op.line, op.col, ExprK::Binario { op: "^".into(), left: Box::new(base), right: Box::new(exponent?) }));
        }
        Ok(base)
    }

    fn parse_postfix(&mut self) -> R<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            let tok = self.peek();
            if tok.kind == "(" {
                self.advance();
                self.nl_ignore.push(true);
                let mut args = Vec::new();
                let mut kwargs: Vec<ArgNomeado> = Vec::new();
                while !self.check(&[")"]) {
                    let t = self.peek();
                    if t.kind == NOME && self.peek_k(1).kind == ":" {
                        self.advance();
                        self.advance();
                        if kwargs.iter().any(|k| k.key == t.key) {
                            return Err(self.error("G102", format!("O argumento '{}' foi informado mais de uma vez.", t.text), Some(&t), None, None));
                        }
                        let v = self.parse_expression()?;
                        kwargs.push(ArgNomeado { line: t.line, col: t.col, name: t.text.clone(), key: t.key.clone(), value: v });
                    } else {
                        if !kwargs.is_empty() {
                            return Err(self.error(
                                "G102",
                                "Argumentos sem nome devem vir antes dos argumentos nomeados.",
                                Some(&t),
                                Some("criar(\"Ana\", idade: 30)".into()),
                                None,
                            ));
                        }
                        args.push(self.parse_expression()?);
                    }
                    if self.matches(&[","]).is_none() {
                        break;
                    }
                }
                if !self.check(&[")"]) {
                    let t = self.peek();
                    let hint = if EXPR_START.contains(&t.kind) { Some("Separe os argumentos com vírgulas.".to_string()) } else { None };
                    return Err(self.error(
                        "G102",
                        format!("Esperava ')' para fechar a chamada iniciada na linha {}, mas encontrei {}.", tok.line, t.describe()),
                        Some(&t),
                        hint,
                        None,
                    ));
                }
                self.advance();
                self.nl_ignore.pop();
                let (l, c) = (expr.line, expr.col);
                expr = Expr::novo(l, c, ExprK::Chamada { callee: Box::new(expr), args, kwargs });
            } else if tok.kind == "[" {
                self.advance();
                self.nl_ignore.push(true);
                if self.check(&["]"]) {
                    return Err(self.error("G105", "Esperava a posição ou chave entre os colchetes.", None, Some("Exemplo: lista[1]".into()), None));
                }
                let index = self.parse_expression()?;
                self.expect("]", "Esperava ']' para fechar o acesso por posição", None)?;
                self.nl_ignore.pop();
                expr = Expr::novo(tok.line, tok.col, ExprK::Indice { obj: Box::new(expr), index: Box::new(index) });
            } else if tok.kind == "." {
                self.advance();
                let t = self.peek();
                if t.kind != NOME && !eh_keyword(t.kind) {
                    return Err(self.error(
                        "G102",
                        format!("Esperava o nome de um campo depois de '.', mas encontrei {}.", t.describe()),
                        Some(&t),
                        Some("Exemplo: pessoa.nome".into()),
                        None,
                    ));
                }
                self.advance();
                expr = Expr::novo(
                    t.line,
                    t.col,
                    ExprK::Campo(Campo { obj: Box::new(expr), name: t.text.clone(), obj_static: RefCell::new(None), member_sym: RefCell::new(None) }),
                );
            } else {
                return Ok(expr);
            }
        }
    }

    fn nome(tok: &Token, key: &str) -> Expr {
        Expr::novo(
            tok.line,
            tok.col,
            ExprK::Nome(Nome {
                name: tok.text.clone(),
                key: key.to_string(),
                length: tok.length,
                res: RefCell::new(Res::Nada),
                sym: RefCell::new(None),
                is_map_key: Cell::new(false),
            }),
        )
    }

    fn parse_primary(&mut self) -> R<Expr> {
        let tok = self.peek();
        let k = tok.kind;
        if k == INTEIRO || k == DECIMAL {
            self.advance();
            let l = match &tok.value {
                TokVal::Inteiro(i) => Lit::Int(i.clone()),
                TokVal::Decimal(x) => Lit::Dec(*x),
                _ => Lit::Nulo,
            };
            return Ok(Expr::novo(tok.line, tok.col, ExprK::Literal(l)));
        }
        if k == TEXTO {
            self.advance();
            return self.text(&tok);
        }
        match k {
            "verdadeiro" => {
                self.advance();
                return Ok(Expr::novo(tok.line, tok.col, ExprK::Literal(Lit::Bool(true))));
            }
            "falso" => {
                self.advance();
                return Ok(Expr::novo(tok.line, tok.col, ExprK::Literal(Lit::Bool(false))));
            }
            "nulo" => {
                self.advance();
                return Ok(Expr::novo(tok.line, tok.col, ExprK::Literal(Lit::Nulo)));
            }
            _ => {}
        }
        if k == NOME {
            self.advance();
            return Ok(Self::nome(&tok, &tok.key));
        }
        if k == "(" {
            self.advance();
            self.nl_ignore.push(true);
            let expr = self.parse_expression()?;
            self.expect(")", &format!("Esperava ')' para fechar o parêntese aberto na linha {}", tok.line), None)?;
            self.nl_ignore.pop();
            return Ok(expr);
        }
        if k == "[" {
            return self.parse_list();
        }
        if k == "{" {
            return self.parse_map();
        }
        if k == "função" {
            return self.parse_anonymous_function();
        }
        if k == "eu" {
            self.advance();
            return Ok(Self::nome(&tok, "eu"));
        }
        if k == "se" {
            self.advance();
            let cond = self.parse_expression()?;
            self.expect_after_condition("então", "se")?;
            let then = self.parse_expression()?;
            if !self.check(&["senão"]) {
                let p = self.peek();
                return Err(self.error(
                    "G102",
                    format!("Uma expressão 'se' precisa de 'senão' com o valor alternativo, mas encontrei {}.", p.describe()),
                    None,
                    Some("defina situação como se nota >= 6 então \"aprovado\" senão \"reprovado\"".into()),
                    None,
                ));
            }
            self.advance();
            let otherwise = self.parse_expression()?;
            return Ok(Expr::novo(tok.line, tok.col, ExprK::SeExpr { cond: Box::new(cond), then: Box::new(then), otherwise: Box::new(otherwise) }));
        }
        if k == NL || k == EOF || k == ";" {
            return Err(self.error("G105", format!("A expressão está incompleta: esperava um valor, mas encontrei {}.", tok.describe()), Some(&tok), None, None));
        }
        if k == "=" {
            return Err(self.error("G109", "Encontrei '=' onde esperava um valor. Para comparar, use '=='.", Some(&tok), None, None));
        }
        if eh_keyword(k) || BLOCK_ENDERS.contains(&k) {
            return Err(self.error("G105", format!("Esperava um valor ou expressão antes de '{}'.", tok.text), Some(&tok), None, None));
        }
        Err(self.error("G105", format!("Esperava um valor ou expressão, mas encontrei {}.", tok.describe()), Some(&tok), None, None))
    }

    fn text(&mut self, tok: &Token) -> R<Expr> {
        let mut parts: Vec<ParteExpr> = Vec::new();
        for p in tok.partes() {
            match p {
                Parte::Texto(s) => parts.push(ParteExpr::Texto(s.clone())),
                Parte::Interp { tokens, .. } => {
                    let mut sub = Parser::novo(tokens.clone(), self.filename.as_deref(), false);
                    sub.nl_ignore = vec![true];
                    sub.prof = self.prof;
                    let r = sub.parse_expression();
                    if sub.aninhamento_excessivo {
                        self.aninhamento_excessivo = true;
                    }
                    let expr = r?;
                    if sub.peek().kind != EOF {
                        let p = sub.peek();
                        return Err(sub.error("G105", "Uma interpolação '{...}' deve conter uma única expressão.", Some(&p), None, None));
                    }
                    parts.push(ParteExpr::Expr(expr));
                }
            }
        }
        if parts.iter().all(|p| matches!(p, ParteExpr::Texto(_))) {
            let s: String = parts.iter().map(|p| if let ParteExpr::Texto(s) = p { s.as_str() } else { "" }).collect();
            return Ok(Expr::novo(tok.line, tok.col, ExprK::Literal(Lit::Texto(s))));
        }
        Ok(Expr::novo(tok.line, tok.col, ExprK::TextoInterpolado(parts)))
    }

    fn parse_list(&mut self) -> R<Expr> {
        let lb = self.advance();
        self.nl_ignore.push(true);
        let mut elements = Vec::new();
        while !self.check(&["]"]) {
            elements.push(self.parse_expression()?);
            if self.matches(&[","]).is_none() {
                break;
            }
        }
        if !self.check(&["]"]) {
            let t = self.peek();
            let hint = if EXPR_START.contains(&t.kind) { Some("Separe os elementos com vírgulas: [1, 2, 3]".to_string()) } else { None };
            return Err(self.error(
                "G102",
                format!("Esperava ']' para fechar a lista iniciada na linha {}, mas encontrei {}.", lb.line, t.describe()),
                Some(&t),
                hint,
                None,
            ));
        }
        self.advance();
        self.nl_ignore.pop();
        Ok(Expr::novo(lb.line, lb.col, ExprK::ListaLit(elements)))
    }

    fn parse_map(&mut self) -> R<Expr> {
        let lb = self.advance();
        self.nl_ignore.push(true);
        let mut pairs = Vec::new();
        while !self.check(&["}"]) {
            let key = self.parse_expression()?;
            if let ExprK::Nome(n) = &key.k {
                n.is_map_key.set(true);
            }
            if !self.check(&[":"]) {
                let t = self.peek();
                return Err(self.error(
                    "G102",
                    format!("Esperava ':' entre a chave e o valor do mapa, mas encontrei {}.", t.describe()),
                    Some(&t),
                    Some("Exemplo: {\"nome\": \"Ana\", \"idade\": 30}".into()),
                    None,
                ));
            }
            self.advance();
            let value = self.parse_expression()?;
            pairs.push((key, value));
            if self.matches(&[","]).is_none() {
                break;
            }
        }
        if !self.check(&["}"]) {
            let t = self.peek();
            let hint = if EXPR_START.contains(&t.kind) { Some("Separe os pares com vírgulas: {\"a\": 1, \"b\": 2}".to_string()) } else { None };
            return Err(self.error(
                "G102",
                format!("Esperava '}}' para fechar o mapa iniciado na linha {}, mas encontrei {}.", lb.line, t.describe()),
                Some(&t),
                hint,
                None,
            ));
        }
        self.advance();
        self.nl_ignore.pop();
        Ok(Expr::novo(lb.line, lb.col, ExprK::MapaLit(pairs)))
    }

    fn parse_anonymous_function(&mut self) -> R<Expr> {
        let kw = self.advance();
        if !self.check(&["("]) {
            let p = self.peek();
            return Err(self.error(
                "G102",
                format!("Esperava '(' depois de 'função', mas encontrei {}.", p.describe()),
                None,
                Some("Uma função sem nome é escrita assim: função(x) retorne x * 2 fim".into()),
                None,
            ));
        }
        let params = self.parse_params()?;
        let mut ret = None;
        if self.matches(&["retorna"]).is_some() {
            ret = Some(self.parse_type()?);
        }
        self.nl_ignore.push(false);
        let body = self.parse_block(&["fim"], &kw, "função")?;
        self.close_block(&kw, "função")?;
        self.nl_ignore.pop();
        let f = Rc::new(Funcao {
            line: kw.line,
            col: kw.col,
            name: RefCell::new("<anônima>".into()),
            key: String::new(),
            params: RefCell::new(params),
            ret,
            body,
            name_line: 0,
            name_col: 0,
            anonima: true,
            param_specs: RefCell::new(Vec::new()),
            ret_spec: RefCell::new(None),
            ctx: RefCell::new(None),
            sym: RefCell::new(None),
        });
        Ok(Expr::novo(kw.line, kw.col, ExprK::FuncaoAnonima(f)))
    }
}
