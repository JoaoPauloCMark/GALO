//! Bytecode da GALO: conjunto de instruções, objetos de código e o formato .galoc.
//!
//! Formato do arquivo .galoc (inteiros multibyte em little-endian):
//!
//!     "GALOC\0"              6 bytes   assinatura
//!     versão do formato      u16
//!     conteúdo:
//!         versão da GALO      texto
//!         nome do programa    texto (vazio se não houver)
//!         arquivo de origem   texto
//!         código principal    objeto de código
//!         módulos importados
//!     CRC32 do conteúdo      u32
//!
//! Textos: tamanho varint + bytes UTF-8. Constantes têm uma marca de 1 byte: N nulo,
//! T verdadeiro, F falso, I inteiro (sinal + magnitude), D decimal (IEEE 754), S texto,
//! C objeto de código, Y verificação de tipo, R registro, K chamada com nomes.

use crate::erros::{GaloErro, Tipo};
use crate::nomes::canonico;
use crate::valores::{repr_value, Spec, Texto, Valor};
use num_bigint::{BigInt, Sign};
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

pub const VERSAO_BYTECODE: u16 = 2;
pub const VERSAO_GALO: &str = "0.4.0";
pub const MAGIC: &[u8] = b"GALOC\x00";

pub mod op {
    pub const NOP: u32 = 0;
    pub const CONST: u32 = 1;
    pub const POP: u32 = 2;
    pub const DUP: u32 = 3;
    pub const LOAD_LOCAL: u32 = 4;
    pub const STORE_LOCAL: u32 = 5;
    pub const LOAD_CELL: u32 = 6;
    pub const STORE_CELL: u32 = 7;
    pub const MAKE_CELL: u32 = 8;
    pub const BOX_LOCAL: u32 = 9;
    pub const LOAD_FREE: u32 = 10;
    pub const STORE_FREE: u32 = 11;
    pub const LOAD_GLOBAL: u32 = 12;
    pub const STORE_GLOBAL: u32 = 13;
    pub const DEFINE_GLOBAL: u32 = 14;
    pub const ADD: u32 = 15;
    pub const SUB: u32 = 16;
    pub const MUL: u32 = 17;
    pub const DIV: u32 = 18;
    pub const IDIV: u32 = 19;
    pub const MOD: u32 = 20;
    pub const POW: u32 = 21;
    pub const NEG: u32 = 22;
    pub const POS: u32 = 23;
    pub const NOT: u32 = 24;
    pub const EQ: u32 = 25;
    pub const NE: u32 = 26;
    pub const LT: u32 = 27;
    pub const LE: u32 = 28;
    pub const GT: u32 = 29;
    pub const GE: u32 = 30;
    pub const IN: u32 = 31;
    pub const JUMP: u32 = 32;
    pub const JUMP_IF_FALSE: u32 = 33;
    pub const JUMP_IF_FALSE_KEEP: u32 = 34;
    pub const JUMP_IF_TRUE_KEEP: u32 = 35;
    pub const CHECK_BOOL: u32 = 36;
    pub const BUILD_LIST: u32 = 37;
    pub const BUILD_MAP: u32 = 38;
    pub const BUILD_STRING: u32 = 39;
    pub const INDEX: u32 = 40;
    pub const STORE_INDEX: u32 = 41;
    pub const GET_FIELD: u32 = 42;
    pub const SET_FIELD: u32 = 43;
    pub const CALL: u32 = 44;
    pub const RETURN: u32 = 45;
    pub const MAKE_FUNCTION: u32 = 46;
    pub const PRINT: u32 = 47;
    pub const PRINT_REPL: u32 = 48;
    pub const ITER_PREPARE: u32 = 49;
    pub const RANGE_PREPARE: u32 = 50;
    pub const REPEAT_PREPARE: u32 = 51;
    pub const FOR_ITER: u32 = 52;
    pub const FOR_ITER2: u32 = 53;
    pub const SETUP_TRY: u32 = 54;
    pub const POP_TRY: u32 = 55;
    pub const RAISE: u32 = 56;
    pub const CHECK_TYPE: u32 = 57;
    pub const IMPORT_MODULE: u32 = 58;
    pub const MAKE_RECORD_TYPE: u32 = 59;
    pub const NEW_RECORD: u32 = 60;
    pub const CALL_KW: u32 = 61;
    pub const ARG_MISSING: u32 = 62;
    pub const MAX_OP: u32 = 62;

    // Opcodes internos da VM nativa: nunca aparecem num .galoc (o carregador recusa tudo acima de
    // MAX_OP). Ficam só na cópia acelerada do código (Codigo::rapido), onde substituem a primeira
    // instrução de uma sequência comum; as instruções seguintes continuam lá, intactas.
    /// `LOAD_LOCAL a; CONST c; ADD|SUB; STORE_LOCAL a` (a += c, a -= c)
    pub const Q_SOMA_LOCAL: u32 = 100;
    /// `LOAD_LOCAL a; LOAD_LOCAL b; INDEX` (a[b])
    pub const Q_INDICE_LOCAIS: u32 = 101;
    /// `LOAD_LOCAL a; LOAD_LOCAL b; <comparação>; JUMP_IF_FALSE`
    pub const Q_COMPARA_LOCAIS: u32 = 102;
    /// `LOAD_LOCAL a; CONST c; <comparação>; JUMP_IF_FALSE`
    pub const Q_COMPARA_CONST: u32 = 103;
    /// `LOAD_LOCAL a; CONST k; INDEX` (a[1], partes[2]...)
    pub const Q_INDICE_CONST: u32 = 104;
    /// `LOAD_LOCAL a; LOAD_LOCAL b; ADD|SUB|MUL; STORE_LOCAL a` (a += b, a -= b, a *= b)
    pub const Q_SOMA_LOCAIS: u32 = 105;
    /// `LOAD_LOCAL a; LOAD_LOCAL b; ADD|SUB|MUL` (a + b...)
    pub const Q_ARIT_LOCAIS: u32 = 106;
    /// `LOAD_LOCAL a; CONST k; ADD|SUB|MUL` (a + 1, n - 2, x * 2.0...)
    pub const Q_ARIT_CONST: u32 = 107;

    pub const NOMES: [&str; 63] = [
        "NOP", "CONST", "POP", "DUP", "LOAD_LOCAL", "STORE_LOCAL", "LOAD_CELL", "STORE_CELL", "MAKE_CELL",
        "BOX_LOCAL", "LOAD_FREE", "STORE_FREE", "LOAD_GLOBAL", "STORE_GLOBAL", "DEFINE_GLOBAL", "ADD", "SUB",
        "MUL", "DIV", "IDIV", "MOD", "POW", "NEG", "POS", "NOT", "EQ", "NE", "LT", "LE", "GT", "GE", "IN",
        "JUMP", "JUMP_IF_FALSE", "JUMP_IF_FALSE_KEEP", "JUMP_IF_TRUE_KEEP", "CHECK_BOOL", "BUILD_LIST",
        "BUILD_MAP", "BUILD_STRING", "INDEX", "STORE_INDEX", "GET_FIELD", "SET_FIELD", "CALL", "RETURN",
        "MAKE_FUNCTION", "PRINT", "PRINT_REPL", "ITER_PREPARE", "RANGE_PREPARE", "REPEAT_PREPARE", "FOR_ITER",
        "FOR_ITER2", "SETUP_TRY", "POP_TRY", "RAISE", "CHECK_TYPE", "IMPORT_MODULE", "MAKE_RECORD_TYPE",
        "NEW_RECORD", "CALL_KW", "ARG_MISSING",
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    Nada,
    Const,
    Local,
    Free,
    Name,
    Jump,
    Count,
    Flag,
    Code,
    TypeCheck,
    Module,
    Record,
    CallInfo,
}

pub fn arg_kind(o: u32) -> ArgKind {
    use op::*;
    match o {
        CONST => ArgKind::Const,
        LOAD_LOCAL | STORE_LOCAL | LOAD_CELL | STORE_CELL | MAKE_CELL | BOX_LOCAL | ARG_MISSING => ArgKind::Local,
        LOAD_FREE | STORE_FREE => ArgKind::Free,
        LOAD_GLOBAL | STORE_GLOBAL | DEFINE_GLOBAL | GET_FIELD | SET_FIELD => ArgKind::Name,
        JUMP | JUMP_IF_FALSE | JUMP_IF_FALSE_KEEP | JUMP_IF_TRUE_KEEP | FOR_ITER | FOR_ITER2 | SETUP_TRY => ArgKind::Jump,
        BUILD_LIST | BUILD_MAP | BUILD_STRING | CALL | PRINT | NEW_RECORD => ArgKind::Count,
        CHECK_BOOL | RETURN | ITER_PREPARE | RANGE_PREPARE => ArgKind::Flag,
        MAKE_FUNCTION => ArgKind::Code,
        CHECK_TYPE => ArgKind::TypeCheck,
        IMPORT_MODULE => ArgKind::Module,
        MAKE_RECORD_TYPE => ArgKind::Record,
        CALL_KW => ArgKind::CallInfo,
        _ => ArgKind::Nada,
    }
}

/// Constante usada por CHECK_TYPE: tipos aceitos + descrição para a mensagem de erro.
#[derive(Clone)]
pub struct TypeCheck {
    pub spec: Spec,
    pub label: String,
}

/// Constante usada por MAKE_RECORD_TYPE.
#[derive(Clone)]
pub struct RecordInfo {
    pub name: String,
    pub fields: Vec<String>,
    pub specs: Vec<Option<Spec>>,
    pub methods: Vec<String>,
}

/// Constante usada por CALL_KW.
#[derive(Clone)]
pub struct CallInfo {
    pub npos: usize,
    pub names: Vec<String>,
}

#[derive(Clone)]
pub enum Const {
    V(Valor),
    Codigo(Rc<Codigo>),
    Tipo(Rc<TypeCheck>),
    Registro(Rc<RecordInfo>),
    Chamada(Rc<CallInfo>),
}

/// Ligação de um objeto de código às globais do módulo em que roda.
pub struct Ligacao {
    pub globais: Rc<crate::valores::Globais>,
    pub slots: Vec<usize>,
    pub internas: Vec<Option<Valor>>,
}

/// Código compilado de uma função (ou do programa principal).
pub struct Codigo {
    pub name: String,
    pub filename: String,
    pub params: Vec<String>,
    pub param_types: Vec<Option<Spec>>,
    pub nlocals: usize,
    pub local_names: Vec<String>,
    pub free_sources: Vec<(u8, usize)>,
    pub free_names: Vec<String>,
    pub return_type: Option<Spec>,
    pub names: Vec<String>,
    pub consts: Vec<Const>,
    pub code: Vec<u32>,
    pub positions: Vec<(u32, u32)>,
    pub defaults: Vec<bool>,
    // Calculados pela VM (não são gravados no .galoc):
    pub keys: OnceCell<Vec<String>>,
    pub typed: OnceCell<bool>,
    pub ligacao: RefCell<Option<Rc<Ligacao>>>,
    /// Cache de campos de registro por instrução: (identificador do tipo, posição do campo).
    pub cache_campos: OnceCell<Box<[std::cell::Cell<(u64, u32)>]>>,
    /// Profundidade máxima da pilha de operandos (None = bytecode que desequilibra a pilha).
    pub profundidade: OnceCell<Option<usize>>,
    /// O que a VM usa ao entrar na função (calculado na primeira chamada).
    pub entrada: OnceCell<Entrada>,
    /// Contagem até compilar e o código de máquina (ver `jit`).
    pub jit: crate::jit::EstadoJit,
}

/// O que a VM precisa ao entrar numa função, calculado uma vez por código.
pub struct Entrada {
    /// Cópia do código com sequências comuns fundidas (ver `acelerar`); é o que a VM executa.
    pub ins: Box<[u32]>,
    pub nparams: usize,
    /// Variáveis locais além dos parâmetros (começam nulas).
    pub extras: usize,
    /// Espaço que a pilha precisa ter livre ao entrar: as variáveis extras mais a profundidade
    /// máxima da pilha de operandos (None: bytecode que desequilibra a pilha).
    pub espaco: Option<usize>,
    pub typed: bool,
}

impl Codigo {
    pub fn novo(name: &str, filename: &str) -> Codigo {
        Codigo {
            name: name.to_string(),
            filename: filename.to_string(),
            params: Vec::new(),
            param_types: Vec::new(),
            nlocals: 0,
            local_names: Vec::new(),
            free_sources: Vec::new(),
            free_names: Vec::new(),
            return_type: None,
            names: Vec::new(),
            consts: Vec::new(),
            code: Vec::new(),
            positions: Vec::new(),
            defaults: Vec::new(),
            keys: OnceCell::new(),
            typed: OnceCell::new(),
            ligacao: RefCell::new(None),
            cache_campos: OnceCell::new(),
            profundidade: OnceCell::new(),
            entrada: OnceCell::new(),
            jit: Default::default(),
        }
    }
    /// Quantos operandos, no máximo, este código empilha além das variáveis locais.
    /// Calculado na primeira execução; None quando o bytecode não mantém a pilha consistente
    /// (só acontece com um .galoc adulterado).
    #[inline]
    pub fn profundidade(&self) -> Option<usize> {
        *self.profundidade.get_or_init(|| profundidade_pilha(self))
    }
    /// Entrada do cache de campos da instrução `indice` (pc / 2).
    #[inline(always)]
    pub fn cache_campo(&self, indice: usize) -> &std::cell::Cell<(u64, u32)> {
        let c = self.cache_campos.get_or_init(|| vec![std::cell::Cell::new((0, 0)); self.code.len() / 2].into_boxed_slice());
        &c[indice]
    }
    pub fn keys(&self) -> &Vec<String> {
        self.keys.get_or_init(|| self.names.iter().map(|n| canonico(n)).collect())
    }
    /// O código que a VM executa: o original com sequências comuns fundidas (mesmas posições).
    #[inline]
    pub fn rapido(&self) -> &[u32] {
        &self.entrada().ins
    }
    #[inline]
    pub fn entrada(&self) -> &Entrada {
        self.entrada.get_or_init(|| {
            let extras = self.nlocals.saturating_sub(self.params.len());
            Entrada {
                ins: acelerar(&self.code),
                nparams: self.params.len(),
                extras,
                espaco: self.profundidade().map(|p| extras + p + 2),
                typed: self.typed(),
            }
        })
    }
    pub fn typed(&self) -> bool {
        *self.typed.get_or_init(|| self.param_types.iter().any(|s| s.is_some()))
    }
    pub fn tem_padroes(&self) -> bool {
        self.defaults.iter().any(|d| *d)
    }
}

pub struct ModuleEntry {
    pub name: String,
    pub code: Rc<Codigo>,
    pub exports: Vec<String>,
}

/// Unidade compilada: um programa .galo completo, com todos os módulos que ele importa.
pub struct Programa {
    pub code: Rc<Codigo>,
    pub program_name: Option<String>,
    pub source_name: String,
    pub galo_version: String,
    pub modules: Vec<ModuleEntry>,
}

// ---------------------------------------------------------------- CRC32 (zlib)

pub fn crc32(dados: &[u8]) -> u32 {
    static TABELA: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABELA.get_or_init(|| {
        let mut t = [0u32; 256];
        for i in 0..256u32 {
            let mut c = i;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
            }
            t[i as usize] = c;
        }
        t
    });
    let mut c = 0xFFFFFFFFu32;
    for &b in dados {
        c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFFFFFF
}

// ---------------------------------------------------------------- gravação

fn w_varint(buf: &mut Vec<u8>, mut n: u64) {
    loop {
        let b = (n & 0x7F) as u8;
        n >>= 7;
        if n != 0 {
            buf.push(b | 0x80);
        } else {
            buf.push(b);
            return;
        }
    }
}

fn w_str(buf: &mut Vec<u8>, s: &str) {
    w_varint(buf, s.len() as u64);
    buf.extend_from_slice(s.as_bytes());
}

fn w_spec(buf: &mut Vec<u8>, spec: &Option<Spec>) {
    match spec {
        None => w_varint(buf, 0),
        Some(s) => {
            w_varint(buf, s.nomes.len() as u64);
            for n in &s.nomes {
                w_str(buf, n);
            }
        }
    }
}

fn w_value(buf: &mut Vec<u8>, c: &Const) {
    match c {
        Const::V(v) => match v {
            Valor::Nulo => buf.push(b'N'),
            Valor::Bool(true) => buf.push(b'T'),
            Valor::Bool(false) => buf.push(b'F'),
            Valor::Int(_) | Valor::Grande(_) => {
                let b = v.como_bigint().unwrap();
                buf.push(b'I');
                buf.push(if b.sign() == Sign::Minus { 1 } else { 0 });
                let mag = b.magnitude();
                let bytes = if mag.bits() == 0 { Vec::new() } else { mag.to_bytes_le() };
                w_varint(buf, bytes.len() as u64);
                buf.extend_from_slice(&bytes);
            }
            Valor::Dec(x) => {
                buf.push(b'D');
                buf.extend_from_slice(&x.to_le_bytes());
            }
            Valor::Texto(t) => {
                buf.push(b'S');
                w_str(buf, &t.s);
            }
            _ => panic!("constante não serializável"),
        },
        Const::Codigo(co) => {
            buf.push(b'C');
            w_code(buf, co);
        }
        Const::Tipo(tc) => {
            buf.push(b'Y');
            w_spec(buf, &if tc.spec.nomes.is_empty() { None } else { Some(tc.spec.clone()) });
            w_str(buf, &tc.label);
        }
        Const::Registro(r) => {
            buf.push(b'R');
            w_str(buf, &r.name);
            w_varint(buf, r.fields.len() as u64);
            for (f, s) in r.fields.iter().zip(r.specs.iter()) {
                w_str(buf, f);
                w_spec(buf, s);
            }
            w_varint(buf, r.methods.len() as u64);
            for m in &r.methods {
                w_str(buf, m);
            }
        }
        Const::Chamada(c) => {
            buf.push(b'K');
            w_varint(buf, c.npos as u64);
            w_varint(buf, c.names.len() as u64);
            for n in &c.names {
                w_str(buf, n);
            }
        }
    }
}

fn w_code(buf: &mut Vec<u8>, co: &Codigo) {
    w_str(buf, &co.name);
    w_str(buf, &co.filename);
    w_varint(buf, co.params.len() as u64);
    for (i, p) in co.params.iter().enumerate() {
        w_str(buf, p);
        w_spec(buf, co.param_types.get(i).unwrap_or(&None));
        buf.push(if co.defaults.get(i).copied().unwrap_or(false) { 1 } else { 0 });
    }
    w_varint(buf, co.nlocals as u64);
    w_varint(buf, co.local_names.len() as u64);
    for n in &co.local_names {
        w_str(buf, n);
    }
    w_varint(buf, co.free_sources.len() as u64);
    for ((kind, idx), name) in co.free_sources.iter().zip(co.free_names.iter()) {
        buf.push(*kind);
        w_varint(buf, *idx as u64);
        w_str(buf, name);
    }
    match &co.return_type {
        None => buf.push(0),
        Some(_) => {
            buf.push(1);
            w_spec(buf, &co.return_type);
        }
    }
    w_varint(buf, co.names.len() as u64);
    for n in &co.names {
        w_str(buf, n);
    }
    w_varint(buf, co.consts.len() as u64);
    for c in &co.consts {
        w_value(buf, c);
    }
    w_varint(buf, co.code.len() as u64);
    for x in &co.code {
        w_varint(buf, *x as u64);
    }
    for (l, c) in &co.positions {
        w_varint(buf, *l as u64);
        w_varint(buf, *c as u64);
    }
}

pub fn dump_module(p: &Programa) -> Vec<u8> {
    let mut payload = Vec::new();
    w_str(&mut payload, &p.galo_version);
    w_str(&mut payload, p.program_name.as_deref().unwrap_or(""));
    w_str(&mut payload, &p.source_name);
    w_code(&mut payload, &p.code);
    w_varint(&mut payload, p.modules.len() as u64);
    for e in &p.modules {
        w_str(&mut payload, &e.name);
        w_code(&mut payload, &e.code);
        w_varint(&mut payload, e.exports.len() as u64);
        for x in &e.exports {
            w_str(&mut payload, x);
        }
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&VERSAO_BYTECODE.to_le_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&crc32(&payload).to_le_bytes());
    out
}

// ---------------------------------------------------------------- leitura

fn erro_bc(code: &str, msg: impl Into<String>, sugestao: Option<&str>, arquivo: &str) -> GaloErro {
    let mut e = GaloErro::novo(Tipo::Bytecode, code, msg).no_arquivo(arquivo);
    e.suggestion = sugestao.map(|s| s.to_string());
    e
}

struct Leitor<'a> {
    data: &'a [u8],
    pos: usize,
    arquivo: &'a str,
}

const SUGESTAO_RECOMPILAR: &str = "Compile novamente o programa com: galo compilar programa.galo";

impl<'a> Leitor<'a> {
    fn fail(&self, detalhe: &str) -> GaloErro {
        erro_bc("G502", format!("O arquivo de bytecode está corrompido ou incompleto ({}).", detalhe), Some(SUGESTAO_RECOMPILAR), self.arquivo)
    }
    fn byte(&mut self) -> Result<u8, GaloErro> {
        if self.pos >= self.data.len() {
            return Err(self.fail("fim inesperado"));
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }
    fn varint_big(&mut self) -> Result<BigInt, GaloErro> {
        // Inteiros enormes são aceitos pelo formato; usamos u64 quando cabe.
        let mut resultado = BigInt::from(0);
        let mut shift = 0u64;
        loop {
            let b = self.byte()?;
            resultado |= BigInt::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                return Ok(resultado);
            }
            shift += 7;
            if shift > 7 * 10_000 {
                return Err(self.fail("número inválido"));
            }
        }
    }
    fn varint(&mut self) -> Result<u64, GaloErro> {
        let mut resultado: u64 = 0;
        let mut shift = 0u32;
        let inicio = self.pos;
        loop {
            let b = self.byte()?;
            if shift < 64 {
                resultado |= ((b & 0x7F) as u64).checked_shl(shift).unwrap_or(0);
            }
            if b & 0x80 == 0 {
                if shift >= 63 && (shift >= 64 || (b & 0x7F) > 1) {
                    // número maior que 64 bits: relê como inteiro grande só para validar
                    self.pos = inicio;
                    let _ = self.varint_big()?;
                    return Ok(u64::MAX);
                }
                return Ok(resultado);
            }
            shift += 7;
            if shift > 7 * 10_000 {
                return Err(self.fail("número inválido"));
            }
        }
    }
    fn tamanho(&mut self) -> Result<usize, GaloErro> {
        let n = self.varint()?;
        Ok(usize::try_from(n).unwrap_or(usize::MAX))
    }
    fn raw(&mut self, n: usize) -> Result<&'a [u8], GaloErro> {
        if n > self.data.len() - self.pos {
            return Err(self.fail("fim inesperado"));
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }
    fn str(&mut self) -> Result<String, GaloErro> {
        let n = self.tamanho()?;
        let bytes = self.raw(n)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| self.fail("texto inválido"))
    }
    fn spec(&mut self) -> Result<Option<Spec>, GaloErro> {
        let n = self.tamanho()?;
        if n == 0 {
            return Ok(None);
        }
        let mut nomes = Vec::new();
        for _ in 0..n {
            nomes.push(self.str()?);
        }
        Ok(Some(Spec::novo(nomes)))
    }
    fn value(&mut self, depth: usize) -> Result<Const, GaloErro> {
        let tag = self.raw(1)?[0];
        Ok(match tag {
            b'N' => Const::V(Valor::Nulo),
            b'T' => Const::V(Valor::Bool(true)),
            b'F' => Const::V(Valor::Bool(false)),
            b'I' => {
                let neg = self.byte()?;
                let nbytes = self.tamanho()?;
                let bytes = self.raw(nbytes)?;
                let mag = BigInt::from_bytes_le(Sign::Plus, bytes);
                Const::V(Valor::de_bigint(if neg != 0 { -mag } else { mag }))
            }
            b'D' => {
                let b = self.raw(8)?;
                Const::V(Valor::Dec(f64::from_le_bytes(b.try_into().unwrap())))
            }
            b'S' => Const::V(Valor::Texto(Texto::novo(self.str()?))),
            b'C' => {
                if depth > 200 {
                    return Err(self.fail("aninhamento excessivo"));
                }
                Const::Codigo(Rc::new(self.code(depth + 1)?))
            }
            b'Y' => {
                let spec = self.spec()?;
                let label = self.str()?;
                Const::Tipo(Rc::new(TypeCheck { spec: spec.unwrap_or_else(|| Spec::novo(Vec::new())), label }))
            }
            b'R' => {
                let name = self.str()?;
                let mut fields = Vec::new();
                let mut specs = Vec::new();
                let n = self.tamanho()?;
                for _ in 0..n {
                    fields.push(self.str()?);
                    specs.push(self.spec()?);
                }
                let nm = self.tamanho()?;
                let mut methods = Vec::new();
                for _ in 0..nm {
                    methods.push(self.str()?);
                }
                Const::Registro(Rc::new(RecordInfo { name, fields, specs, methods }))
            }
            b'K' => {
                let npos = self.tamanho()?;
                let n = self.tamanho()?;
                let mut names = Vec::new();
                for _ in 0..n {
                    names.push(self.str()?);
                }
                Const::Chamada(Rc::new(CallInfo { npos, names }))
            }
            other => {
                let repr = python_bytes_repr(&[other]);
                return Err(self.fail(&format!("marca de constante desconhecida {}", repr)));
            }
        })
    }
    fn code(&mut self, depth: usize) -> Result<Codigo, GaloErro> {
        let name = self.str()?;
        let filename = self.str()?;
        let mut co = Codigo::novo(&name, &filename);
        let nparams = self.tamanho()?;
        for _ in 0..nparams {
            co.params.push(self.str()?);
            co.param_types.push(self.spec()?);
            co.defaults.push(self.byte()? != 0);
        }
        co.nlocals = self.tamanho()?;
        let nl = self.tamanho()?;
        for _ in 0..nl {
            co.local_names.push(self.str()?);
        }
        let nfree = self.tamanho()?;
        for _ in 0..nfree {
            let kind = self.byte()?;
            let idx = self.tamanho()?;
            co.free_sources.push((kind, idx));
            co.free_names.push(self.str()?);
        }
        if self.byte()? != 0 {
            co.return_type = self.spec()?;
        }
        let nn = self.tamanho()?;
        for _ in 0..nn {
            co.names.push(self.str()?);
        }
        let nc = self.tamanho()?;
        for _ in 0..nc {
            co.consts.push(self.value(depth)?);
        }
        let n = self.tamanho()?;
        for _ in 0..n {
            let x = self.varint()?;
            co.code.push(u32::try_from(x).unwrap_or(u32::MAX));
        }
        for _ in 0..n / 2 {
            let l = self.varint()?;
            let c = self.varint()?;
            co.positions.push((u32::try_from(l).unwrap_or(u32::MAX), u32::try_from(c).unwrap_or(u32::MAX)));
        }
        Ok(co)
    }
}

/// repr() de bytes do Python (para mensagens).
pub fn python_bytes_repr(b: &[u8]) -> String {
    let mut s = String::from("b'");
    for &c in b {
        match c {
            b'\\' => s.push_str("\\\\"),
            b'\'' => s.push_str("\\'"),
            b'\t' => s.push_str("\\t"),
            b'\n' => s.push_str("\\n"),
            b'\r' => s.push_str("\\r"),
            0x20..=0x7e => s.push(c as char),
            _ => s.push_str(&format!("\\x{:02x}", c)),
        }
    }
    s.push('\'');
    s
}

pub fn load_module(data: &[u8], arquivo: &str) -> Result<Programa, GaloErro> {
    if !data.starts_with(MAGIC) {
        return Err(erro_bc("G502", "Este arquivo não é um programa GALO compilado (.galoc).",
                           Some("Para executar código-fonte, use: galo executar programa.galo"), arquivo));
    }
    if data.len() < MAGIC.len() + 2 + 4 {
        return Err(erro_bc("G502", "O arquivo de bytecode está incompleto.", None, arquivo));
    }
    let versao = u16::from_le_bytes([data[6], data[7]]);
    if versao != VERSAO_BYTECODE {
        return Err(erro_bc(
            "G503",
            format!("Este bytecode usa o formato versão {}, mas esta GALO entende a versão {}.", versao, VERSAO_BYTECODE),
            Some("Compile o programa novamente com a versão atual: galo compilar programa.galo"),
            arquivo,
        ));
    }
    let payload = &data[MAGIC.len() + 2..data.len() - 4];
    let crc = u32::from_le_bytes(data[data.len() - 4..].try_into().unwrap());
    if crc32(payload) != crc {
        return Err(erro_bc("G502", "O arquivo de bytecode está corrompido (soma de verificação inválida).",
                           Some(SUGESTAO_RECOMPILAR), arquivo));
    }
    let mut r = Leitor { data: payload, pos: 0, arquivo };
    let galo_version = r.str()?;
    let program_name = r.str()?;
    let source_name = r.str()?;
    let code = Rc::new(r.code(0)?);
    let nm = r.tamanho()?;
    let mut modules = Vec::new();
    for _ in 0..nm {
        let name = r.str()?;
        let mcode = Rc::new(r.code(0)?);
        let ne = r.tamanho()?;
        let mut exports = Vec::new();
        for _ in 0..ne {
            exports.push(r.str()?);
        }
        modules.push(ModuleEntry { name, code: mcode, exports });
    }
    if r.pos != payload.len() {
        return Err(r.fail("dados extras no final"));
    }
    verify(&code, arquivo, None, modules.len())?;
    for e in &modules {
        verify(&e.code, arquivo, None, modules.len())?;
    }
    Ok(Programa {
        code,
        program_name: if program_name.is_empty() { None } else { Some(program_name) },
        source_name,
        galo_version,
        modules,
    })
}

// ---------------------------------------------------------------- verificação

/// Confere se o bytecode é bem formado antes de executá-lo.
pub fn verify(co: &Codigo, arquivo: &str, pai: Option<&Codigo>, module_count: usize) -> Result<(), GaloErro> {
    let bad = |detalhe: &str| {
        erro_bc("G502", format!("Bytecode inválido na função '{}': {}.", co.name, detalhe), Some(SUGESTAO_RECOMPILAR), arquivo)
    };
    let n = co.code.len();
    if n % 2 != 0 {
        return Err(bad("tamanho ímpar"));
    }
    if co.positions.len() != n / 2 {
        return Err(bad("tabela de posições inconsistente"));
    }
    if co.params.len() > co.nlocals {
        return Err(bad("mais parâmetros do que variáveis locais"));
    }
    if !co.defaults.is_empty() && co.defaults.len() != co.params.len() {
        return Err(bad("tabela de valores padrão inconsistente"));
    }
    if n == 0 || !(co.code[n - 2] == op::RETURN || co.code[n - 2] == op::JUMP) {
        return Err(bad("o código não termina com um retorno"));
    }
    if let Some(p) = pai {
        for (kind, idx) in &co.free_sources {
            if *kind == 0 && *idx >= p.nlocals {
                return Err(bad("captura de variável inexistente"));
            }
            if *kind == 1 && *idx >= p.free_sources.len() {
                return Err(bad("captura de variável inexistente"));
            }
            if *kind != 0 && *kind != 1 {
                return Err(bad("tipo de captura desconhecido"));
            }
        }
    } else if !co.free_sources.is_empty() {
        return Err(bad("o programa principal não pode capturar variáveis"));
    }
    let nconsts = co.consts.len();
    let mut pc = 0;
    while pc < n {
        let o = co.code[pc];
        let arg = co.code[pc + 1] as usize;
        if o > op::MAX_OP {
            return Err(bad(&format!("instrução desconhecida {}", o)));
        }
        match arg_kind(o) {
            ArgKind::Const if arg >= nconsts => return Err(bad("constante inexistente")),
            ArgKind::Local if arg >= co.nlocals => return Err(bad("variável local inexistente")),
            ArgKind::Free if arg >= co.free_sources.len() => return Err(bad("variável capturada inexistente")),
            ArgKind::Name if arg >= co.names.len() => return Err(bad("nome inexistente")),
            ArgKind::Jump if arg % 2 != 0 || arg > n => return Err(bad("desvio para posição inválida")),
            ArgKind::Code if arg >= nconsts || !matches!(co.consts[arg], Const::Codigo(_)) => {
                return Err(bad("função inexistente"))
            }
            ArgKind::TypeCheck if arg >= nconsts || !matches!(co.consts[arg], Const::Tipo(_)) => {
                return Err(bad("verificação de tipo inexistente"))
            }
            ArgKind::Record if arg >= nconsts || !matches!(co.consts[arg], Const::Registro(_)) => {
                return Err(bad("descrição de registro inexistente"))
            }
            ArgKind::CallInfo if arg >= nconsts || !matches!(co.consts[arg], Const::Chamada(_)) => {
                return Err(bad("descrição de chamada inexistente"))
            }
            ArgKind::Module if arg >= module_count => return Err(bad("módulo inexistente")),
            _ => {}
        }
        pc += 2;
    }
    for c in &co.consts {
        if let Const::Codigo(f) = c {
            verify(f, arquivo, Some(co), module_count)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- profundidade da pilha

/// Analisa o fluxo do código e calcula a profundidade máxima da pilha de operandos.
///
/// A máquina virtual usa o resultado para reservar espaço uma única vez por quadro e então
/// empilhar e desempilhar sem conferências. Por isso a análise também recusa (None) qualquer
/// código que desempilhe mais do que empilhou, que chegue a uma mesma instrução com alturas
/// impossíveis de limitar, que passe do fim do código ou use índices inexistentes.
/// Cópia do código em que a primeira instrução de algumas sequências comuns vira um opcode
/// interno que faz a sequência inteira de uma vez (com caminho rápido para inteiros e listas).
/// Só a primeira instrução muda: um desvio que caia no meio da sequência encontra as instruções
/// originais, e quando o caminho rápido não se aplica o opcode interno faz só o que a primeira
/// instrução faria. As posições não mudam (erros, rastros e caches por instrução continuam valendo).
pub fn acelerar(code: &[u32]) -> Box<[u32]> {
    use op::*;
    let mut q = code.to_vec();
    let n = code.len() / 2;
    let o = |k: usize| code[2 * k];
    let a = |k: usize| code[2 * k + 1];
    let comparacao = |x: u32| matches!(x, LT | LE | GT | GE | EQ | NE);
    let aritmetica = |x: u32| matches!(x, ADD | SUB | MUL);
    for k in 0..n {
        if o(k) != LOAD_LOCAL {
            continue;
        }
        let tem = |m: usize| k + m < n;
        if tem(3) && o(k + 1) == CONST && (o(k + 2) == ADD || o(k + 2) == SUB) && o(k + 3) == STORE_LOCAL && a(k + 3) == a(k) {
            q[2 * k] = Q_SOMA_LOCAL;
        } else if tem(3) && o(k + 1) == LOAD_LOCAL && aritmetica(o(k + 2)) && o(k + 3) == STORE_LOCAL && a(k + 3) == a(k) {
            q[2 * k] = Q_SOMA_LOCAIS;
        } else if tem(3) && o(k + 1) == LOAD_LOCAL && comparacao(o(k + 2)) && o(k + 3) == JUMP_IF_FALSE {
            q[2 * k] = Q_COMPARA_LOCAIS;
        } else if tem(3) && o(k + 1) == CONST && comparacao(o(k + 2)) && o(k + 3) == JUMP_IF_FALSE {
            q[2 * k] = Q_COMPARA_CONST;
        } else if tem(2) && o(k + 1) == LOAD_LOCAL && o(k + 2) == INDEX {
            q[2 * k] = Q_INDICE_LOCAIS;
        } else if tem(2) && o(k + 1) == CONST && o(k + 2) == INDEX {
            q[2 * k] = Q_INDICE_CONST;
        } else if tem(2) && o(k + 1) == LOAD_LOCAL && aritmetica(o(k + 2)) {
            q[2 * k] = Q_ARIT_LOCAIS;
        } else if tem(2) && o(k + 1) == CONST && aritmetica(o(k + 2)) {
            q[2 * k] = Q_ARIT_CONST;
        }
    }
    q.into_boxed_slice()
}

pub fn profundidade_pilha(co: &Codigo) -> Option<usize> {
    use op::*;
    const LIMITE: i64 = 1 << 20;
    let n = co.code.len() / 2;
    if co.code.len() % 2 != 0 || n == 0 {
        return None;
    }
    // faixa [mín, máx] de alturas com que cada instrução pode ser alcançada
    let mut faixa: Vec<Option<(i64, i64)>> = vec![None; n];
    let mut pendentes: Vec<usize> = vec![0];
    faixa[0] = Some((0, 0));
    let mut maximo = 0i64;
    let mut passos = 0usize;
    let limite_passos = 8 * n + 64;
    let nconsts = co.consts.len();
    while let Some(i) = pendentes.pop() {
        passos += 1;
        if passos > limite_passos {
            return None;
        }
        let (lo, hi) = faixa[i]?;
        let o = co.code[2 * i];
        let a = co.code[2 * i + 1] as usize;
        let ai = a as i64;
        let ok_arg = match arg_kind(o) {
            ArgKind::Const => a < nconsts,
            ArgKind::Local => a < co.nlocals,
            ArgKind::Free => a < co.free_sources.len(),
            ArgKind::Name => a < co.names.len(),
            ArgKind::Jump => a % 2 == 0 && a / 2 < n,
            ArgKind::Code => matches!(co.consts.get(a), Some(Const::Codigo(_))),
            ArgKind::TypeCheck => matches!(co.consts.get(a), Some(Const::Tipo(_))),
            ArgKind::Record => matches!(co.consts.get(a), Some(Const::Registro(_))),
            ArgKind::CallInfo => matches!(co.consts.get(a), Some(Const::Chamada(_))),
            _ => true,
        };
        if !ok_arg || o > MAX_OP {
            return None;
        }
        let alvo = a / 2;
        // (operandos exigidos, efeito ao seguir, desvio (destino, efeito), segue para a próxima)
        let (precisa, efeito, desvio, segue): (i64, i64, Option<(usize, i64)>, bool) = match o {
            NOP | MAKE_CELL | BOX_LOCAL | POP_TRY => (0, 0, None, true),
            CONST | LOAD_LOCAL | LOAD_CELL | LOAD_FREE | LOAD_GLOBAL | MAKE_FUNCTION | IMPORT_MODULE
            | ARG_MISSING => (0, 1, None, true),
            POP | STORE_LOCAL | STORE_CELL | STORE_FREE | STORE_GLOBAL | DEFINE_GLOBAL | PRINT_REPL => {
                (1, -1, None, true)
            }
            DUP => (1, 1, None, true),
            ADD | SUB | MUL | DIV | IDIV | MOD | POW | EQ | NE | LT | LE | GT | GE | IN | INDEX => {
                (2, -1, None, true)
            }
            NEG | POS | NOT | CHECK_BOOL | GET_FIELD | ITER_PREPARE | REPEAT_PREPARE | CHECK_TYPE => {
                (1, 0, None, true)
            }
            JUMP => (0, 0, Some((alvo, 0)), false),
            JUMP_IF_FALSE => (1, -1, Some((alvo, -1)), true),
            JUMP_IF_FALSE_KEEP | JUMP_IF_TRUE_KEEP => (1, -1, Some((alvo, 0)), true),
            BUILD_LIST | BUILD_STRING => (ai, 1 - ai, None, true),
            BUILD_MAP => (2 * ai, 1 - 2 * ai, None, true),
            STORE_INDEX => (3, -3, None, true),
            SET_FIELD => (2, -2, None, true),
            CALL => (ai + 1, -ai, None, true),
            CALL_KW => {
                let total = match &co.consts[a] {
                    Const::Chamada(c) => (c.npos + c.names.len()) as i64,
                    _ => return None,
                };
                (total + 1, -total, None, true)
            }
            RETURN | RAISE => (1, -1, None, false),
            PRINT => (ai, -ai, None, true),
            RANGE_PREPARE => {
                if a != 0 {
                    (3, -2, None, true)
                } else {
                    (2, -1, None, true)
                }
            }
            FOR_ITER => (1, 1, Some((alvo, -1)), true),
            FOR_ITER2 => (1, 2, Some((alvo, -1)), true),
            SETUP_TRY => (0, 0, Some((alvo, 1)), true),
            NEW_RECORD => (ai + 1, -ai, None, true),
            MAKE_RECORD_TYPE => {
                let k = match &co.consts[a] {
                    Const::Registro(r) => r.methods.len() as i64,
                    _ => return None,
                };
                (k + 1, -k, None, true)
            }
            _ => return None,
        };
        if lo < precisa || precisa < 0 {
            return None;
        }
        // a instrução, no meio do caminho, pode chegar a hi + efeito (FOR_ITER2: +2)
        maximo = maximo.max(hi).max(hi + efeito);
        let mut seguir = |destino: usize, ef: i64| -> bool {
            let nova = (lo + ef, hi + ef);
            if nova.1 > LIMITE || destino >= n {
                return false;
            }
            let junta = match faixa[destino] {
                None => nova,
                Some((a, b)) => (a.min(nova.0), b.max(nova.1)),
            };
            if faixa[destino] != Some(junta) {
                faixa[destino] = Some(junta);
                pendentes.push(destino);
            }
            true
        };
        if let Some((d, ef)) = desvio {
            if !seguir(d, ef) {
                return None;
            }
        }
        if segue && !seguir(i + 1, efeito) {
            return None;
        }
    }
    if maximo > LIMITE {
        return None;
    }
    Some(maximo as usize)
}

// ---------------------------------------------------------------- desmontagem

fn curto(c: &Const) -> String {
    match c {
        Const::Codigo(f) => format!("<função {}>", f.name),
        Const::Tipo(t) => format!("<tipo {} para {}>", t.spec.nomes.join(" ou "), t.label),
        Const::Registro(r) => format!("<registro {}({})>", r.name, r.fields.join(", ")),
        Const::Chamada(k) => format!("<{} posicionais; nomeados: {}>", k.npos, k.names.join(", ")),
        Const::V(v) => {
            let texto = repr_value(v).unwrap_or_default();
            if texto.chars().count() <= 40 {
                texto
            } else {
                texto.chars().take(37).collect::<String>() + "..."
            }
        }
    }
}

pub fn disassemble_module(p: &Programa) -> Vec<String> {
    let mut out = Vec::new();
    disassemble(&p.code, &mut out);
    for (i, e) in p.modules.iter().enumerate() {
        out.push(String::new());
        let exp = if e.exports.is_empty() { "nada".to_string() } else { e.exports.join(", ") };
        out.push(format!("######## módulo {}: {} (exporta: {})", i, e.name, exp));
        disassemble(&e.code, &mut out);
    }
    out
}

pub fn disassemble(co: &Codigo, out: &mut Vec<String>) {
    let header = if co.name == "<programa>" {
        "programa principal".to_string()
    } else if co.name.starts_with("<módulo") {
        co.name.trim_matches(|c| c == '<' || c == '>').to_string()
    } else {
        format!("função {}", co.name)
    };
    out.push(format!("== {} ==", header));
    if !co.params.is_empty() {
        let mostrados: Vec<String> = co
            .params
            .iter()
            .zip(co.param_types.iter())
            .map(|(p, s)| match s {
                Some(s) => format!("{} como {}", p, s.nomes.join(" ou ")),
                None => p.clone(),
            })
            .collect();
        out.push(format!("parâmetros: {}", mostrados.join(", ")));
    }
    if let Some(rt) = &co.return_type {
        out.push(format!("retorna: {}", rt.nomes.join(" ou ")));
    }
    out.push(format!(
        "variáveis locais: {}   capturadas: {}   constantes: {}",
        co.nlocals,
        co.free_sources.len(),
        co.consts.len()
    ));
    let mut ultima: Option<u32> = None;
    let mut pc = 0;
    while pc < co.code.len() {
        let o = co.code[pc];
        let arg = co.code[pc + 1] as usize;
        let line = co.positions[pc / 2].0;
        let line_txt = if Some(line) != ultima { format!("{:>4}", line) } else { "    ".to_string() };
        ultima = Some(line);
        let detalhe = match arg_kind(o) {
            ArgKind::Const | ArgKind::Code | ArgKind::TypeCheck | ArgKind::Record | ArgKind::CallInfo => {
                format!("{} ({})", arg, curto(&co.consts[arg]))
            }
            ArgKind::Local => {
                let nome = co.local_names.get(arg).cloned().unwrap_or_else(|| "?".into());
                format!("{} ({})", arg, nome)
            }
            ArgKind::Free => format!("{} ({})", arg, co.free_names[arg]),
            ArgKind::Name => format!("{} ({})", arg, co.names[arg]),
            ArgKind::Jump => format!("-> {}", arg),
            ArgKind::Count | ArgKind::Flag | ArgKind::Module => arg.to_string(),
            ArgKind::Nada => String::new(),
        };
        out.push(format!("{}  {:>5}  {:<20}{}", line_txt, pc, op::NOMES[o as usize], detalhe));
        pc += 2;
    }
    for c in &co.consts {
        if let Const::Codigo(f) = c {
            out.push(String::new());
            disassemble(f, out);
        }
    }
}
