//! Geração de código de máquina (Cranelift) a partir do bytecode analisado.
//!
//! A pilha de operandos é virtual: cada posição é um valor SSA (inteiro, decimal ou booleano de
//! tipo conhecido, ou o par tipo/conteúdo de um `Valor` qualquer). Nada vai para a memória da VM
//! até uma saída, quando tudo o que estava em registradores é gravado no quadro.
//!
//! Variáveis locais: o quadro na memória está sempre em dia (cada atribuição grava lá; o tipo só
//! é gravado quando muda), então as saídas não precisam devolver variáveis. As de tipo numérico
//! ou booleano conhecido também ficam em registradores, de onde são lidas; as outras são lidas da
//! memória, que é a dona do valor (a leitura empresta, sem mexer na contagem de referências).
//!
//! Posse: um par "dono" precisa ser liberado (`galo_jit_soltar`) ou entregue; um par emprestado
//! (de uma variável local ou de uma constante) vira dono com `galo_jit_copiar` quando precisa
//! sobreviver (gravado em outra variável, numa lista, numa saída...).

// os endereços das funções de apoio entram no código como números
#![allow(function_casts_as_integer)]

use super::ajuda as h;
use super::analise::{tipo_binario, Analise, T, NENHUM};
use super::{etiqueta as et, ERRO, MAX_FAIXAS_SAIDA, NAO_ENTROU, OFF_AJUSTE, OFF_ALTURA, OFF_ARG, OFF_FAIXAS, OFF_LIG, OFF_PC, OFF_QUADRO, OFF_TMP, RETORNOU, SAIU};
use crate::bytecode::{op, Codigo, Const};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, AbiParam, Block, BlockArg, InstBuilder, MemFlagsData, SigRef, Signature, Type, Value};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa};
use cranelift_codegen::{settings, settings::Configurable, Context};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use std::collections::HashMap;

const I64: Type = types::I64;
const I32: Type = types::I32;
const I8: Type = types::I8;
const F64: Type = types::F64;

/// Inteiros até 2^53 viram decimais sem arredondar (o mesmo limite do interpretador).
const EXATO: i64 = 1 << 53;

/// Bits das etiquetas dos contêineres (o que o coletor de ciclos acompanha): lista, mapa,
/// função, método, tipo, registro e célula.
const CONTEINERES: i64 = (1 << 7) | (1 << 8) | (1 << 9) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 16);

/// Uma posição da pilha virtual.
#[derive(Clone, Copy)]
enum Ent {
    Int(Value),
    Dec(Value),
    /// I8 (0 ou 1).
    Bool(Value),
    Nulo,
    /// Valor qualquer. `local`: emprestado da variável local (NENHUM: de uma constante, ou dono).
    Val { tag: Value, pay: Value, dono: bool, local: u32 },
    /// Iterador de faixa: os campos ficam nas variáveis `fx*` desta profundidade.
    Faixa(usize),
}

/// Falha ao gerar (situação que o gerador não trata): a função fica sem JIT.
struct Recusa;
type R<T> = Result<T, Recusa>;

/// Gerador de código do processador: [0] rápido de compilar (camada 1, que roda pouco e só
/// anota tipos: sem otimizações e com o alocador de registradores de passada única); [1]
/// otimizado (camada 2).
fn isa(otimizado: bool) -> Option<OwnedTargetIsa> {
    let mut f = settings::builder();
    let ok = f.set("opt_level", if otimizado { "speed" } else { "none" }).is_ok()
        && f.set("regalloc_algorithm", if otimizado { "backtracking" } else { "single_pass" }).is_ok()
        && f.set("enable_verifier", if cfg!(debug_assertions) { "true" } else { "false" }).is_ok();
    let _ = f.set("enable_probestack", "false");
    if !ok {
        None
    } else {
        cranelift_native::builder().ok().and_then(|b| b.finish(settings::Flags::new(f)).ok())
    }
}

thread_local! {
    static ISA: [Option<OwnedTargetIsa>; 2] = [isa(false), isa(true)];
}

/// Gera o código; devolve também os valores que ele supõe vivos (funções embutidas, comparadas
/// pelo endereço).
pub fn gerar(
    co: &Codigo,
    an: &Analise,
    lig: &crate::bytecode::Ligacao,
    perfil: &super::Perfil,
    camada: u8,
) -> Option<(Vec<u8>, Vec<crate::valores::Valor>, Vec<Box<[u32]>>)> {
    ISA.with(|isas| {
        let isa = isas[(camada >= 2) as usize].as_ref()?;
        let cc = isa.default_call_conv();
        let mut ctx = Context::new();
        ctx.func.signature.params.push(AbiParam::new(I64));
        ctx.func.signature.params.push(AbiParam::new(I32));
        ctx.func.signature.returns.push(AbiParam::new(I32));
        ctx.func.signature.call_conv = cc;
        let mut fbc = FunctionBuilderContext::new();
        let fcfg = isa.frontend_config();
        let mut vivos: Vec<crate::valores::Valor> = Vec::new();
        let mut ajustes: Vec<Box<[u32]>> = Vec::new();
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
            let mut g = G::novo(b, co, an, cc, lig);
            g.perfil = perfil as *const super::Perfil as i64;
            g.end_tipos = perfil.tipos.as_ptr() as i64;
            g.camada = camada;
            let r = g.tudo();
            vivos = std::mem::take(&mut g.vivos);
            ajustes = g.ajustes.drain().map(|(_, b)| b).collect();
            g.b.seal_all_blocks();
            g.b.finalize(fcfg);
            r.is_ok()
        }))
        .unwrap_or(false);
        if !ok {
            return None;
        }
        if std::env::var("GALO_JIT_CLIF").is_ok_and(|v| v == "1") {
            eprintln!("; ---- {} ----\n{}", co.name, ctx.func.display());
        }
        let (bytes, sem_relocacoes) = {
            let code = ctx.compile(&**isa, &mut Default::default()).ok()?;
            (code.code_buffer().to_vec(), code.buffer.relocs().is_empty())
        };
        if std::env::var("GALO_JIT_CLIF").is_ok_and(|v| v == "2") {
            eprintln!("; ---- {} (otimizado) ----\n{}", co.name, ctx.func.display());
        }
        if !sem_relocacoes {
            return None;
        }
        Some((bytes, vivos, ajustes))
    })
}

/// Tipo do resultado se `alvo` pode ser embutida numa chamada com argumentos desses tipos: um só
/// trecho reto, sem efeitos, só com os parâmetros, constantes e contas de tipo conhecido até o
/// primeiro `retorne` (refazer a chamada no interpretador, numa saída, não muda nada).
fn embutivel(alvo: &Codigo, args: &[T]) -> Option<T> {
    use op::*;
    if alvo.return_type.is_some()
        || alvo.param_types.iter().any(|p| p.is_some())
        || alvo.tem_padroes()
        || alvo.params.len() != args.len()
        || alvo.nlocals != alvo.params.len()
        || !alvo.free_sources.is_empty()
    {
        return None;
    }
    let numero = |t: T| matches!(t, T::Int | T::Dec);
    let mut p: Vec<T> = Vec::new();
    for k in 0..(alvo.code.len() / 2).min(64) {
        let (o, a) = (alvo.code[2 * k], alvo.code[2 * k + 1] as usize);
        match o {
            LOAD_LOCAL => p.push(*args.get(a)?),
            CONST => p.push(match alvo.consts.get(a)? {
                Const::V(crate::valores::Valor::Int(_)) => T::Int,
                Const::V(crate::valores::Valor::Dec(_)) => T::Dec,
                Const::V(crate::valores::Valor::Bool(_)) => T::Bool,
                Const::V(crate::valores::Valor::Nulo) => T::Nulo,
                _ => return None,
            }),
            ADD | SUB | MUL | DIV | IDIV | MOD | LT | LE | GT | GE | EQ | NE => {
                let b = p.pop()?;
                let x = p.pop()?;
                if !(numero(x) && numero(b)) {
                    return None;
                }
                let t = tipo_binario(o, x, b);
                if !matches!(t, T::Int | T::Dec | T::Bool) {
                    return None;
                }
                p.push(t);
            }
            NEG | POS => {
                let x = *p.last()?;
                if !numero(x) {
                    return None;
                }
            }
            NOT => {
                if *p.last()? != T::Bool {
                    return None;
                }
            }
            RETURN => {
                let r = p.pop()?;
                return if p.is_empty() && r.registrador() { Some(r) } else { None };
            }
            _ => return None,
        }
    }
    None
}

struct G<'a, 'b> {
    b: FunctionBuilder<'b>,
    an: &'a Analise,
    co: &'a Codigo,
    cc: CallConv,
    mf: MemFlagsData,
    ctx: Value,
    vq: Variable,
    li: Vec<Variable>,
    lf: Vec<Variable>,
    lb: Vec<Variable>,
    si: Vec<Variable>,
    sf: Vec<Variable>,
    sb: Vec<Variable>,
    st: Vec<Variable>,
    sp: Vec<Variable>,
    fa: Vec<Variable>,
    ff: Vec<Variable>,
    fp: Vec<Variable>,
    fz: Vec<Variable>,
    blocos: Vec<Option<Block>>,
    pilha: Vec<Ent>,
    tipos: Vec<T>,
    /// Por variável: a memória guarda um valor trivial (ver `Estado::triv`).
    triv: Vec<bool>,
    sigs: HashMap<usize, SigRef>,
    nl: usize,
    lig: &'a crate::bytecode::Ligacao,
    /// Endereços do perfil desta compilação e do vetor de tipos vistos.
    perfil: i64,
    end_tipos: i64,
    camada: u8,
    /// Funções internas reconhecidas (pelo valor SSA do conteúdo da constante): `raiz`...
    intrinsecas: HashMap<Value, Intrinseca>,
    /// Valores lidos de globais (conteúdo SSA -> número da global): candidatos a embutir.
    globais_lidas: HashMap<Value, usize>,
    /// Valores que o código supõe vivos (funções embutidas).
    vivos: Vec<crate::valores::Valor>,
    /// Trecho puro em andamento: instrução do começo e a pilha lá (ver `instrucao_pura`).
    regiao: Option<(usize, Vec<Ent>)>,
    /// Conferências adiadas até o fim do trecho (I8: verdadeiro = sair).
    adiado: Option<Value>,
    /// Soma de `r - r` dos resultados decimais do trecho (NaN: algum não era finito).
    adiado_f: Option<Value>,
    /// Por variável local: registro já conferido neste trecho (tipo e endereço dos valores). O
    /// vetor de valores de um registro nunca muda de tamanho nem de lugar.
    registros: Vec<Option<(u64, Value, bool)>>,
    /// Por variável local: lista compacta já conferida neste trecho (tipo do vetor, endereço e
    /// tamanho do `Vec`, e se pode ser escrita: ninguém lendo). Vale até a variável mudar ou uma
    /// função de apoio rodar (que pode mudar a lista).
    listas: Vec<Option<(i64, Value, Value, bool)>>,
    /// Blocos de saída já gerados (frios), pela descrição da saída: saídas iguais vão para o
    /// mesmo bloco.
    saidas: HashMap<Vec<u64>, Block>,
    /// Listas de ajustes das saídas (ver `super::aplicar_ajustes`), sem repetição.
    ajustes: HashMap<Vec<u32>, Box<[u32]>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intrinseca {
    Raiz,
}

/// Função GALO conhecida na compilação (o valor de uma global), chamada direto: o que a chamada
/// leria dela na execução vira constante.
#[derive(Clone, Copy)]
struct Conhecida {
    /// O que o `Valor::Funcao` guarda: o endereço do bloco do `Rc<Closure>`.
    clo: i64,
    /// Endereço do `Codigo` (o valor dentro do Rc).
    code: i64,
    extras: usize,
    espaco: usize,
    nlocais: usize,
    /// Endereço da `Ligacao` da função.
    lig: i64,
}

impl<'a, 'b> G<'a, 'b> {
    fn novo(mut b: FunctionBuilder<'b>, co: &'a Codigo, an: &'a Analise, cc: CallConv, lig: &'a crate::bytecode::Ligacao) -> G<'a, 'b> {
        let nl = an.nlocais;
        let maxp = an.prof.iter().filter(|&&p| p != NENHUM).max().copied().unwrap_or(0) as usize + 4;
        let mut vars = |n: usize, t: Type| -> Vec<Variable> { (0..n).map(|_| b.declare_var(t)).collect() };
        let li = vars(nl, I64);
        let lf = vars(nl, F64);
        let lb = vars(nl, I8);
        let si = vars(maxp, I64);
        let sf = vars(maxp, F64);
        let sb = vars(maxp, I8);
        let st = vars(maxp, I64);
        let sp = vars(maxp, I64);

        let fa = vars(maxp, I64);
        let ff = vars(maxp, I64);
        let fp = vars(maxp, I64);
        let fz = vars(maxp, I8);
        let vq = b.declare_var(I64);
        let entrada = b.create_block();
        b.append_block_params_for_function_params(entrada);
        b.switch_to_block(entrada);
        let ctx = b.block_params(entrada)[0];
        G {
            b,
            an,
            co,
            cc,
            mf: MemFlagsData::trusted(),
            ctx,
            vq,
            li,
            lf,
            lb,
            si,
            sf,
            sb,
            st,
            sp,
            fa,
            ff,
            fp,
            fz,
            blocos: vec![None; an.n],
            pilha: Vec::new(),
            tipos: vec![T::Nada; nl],
            triv: vec![false; nl],
            sigs: HashMap::new(),
            nl,
            lig,
            perfil: 0,
            end_tipos: 0,
            camada: 1,
            intrinsecas: HashMap::new(),
            globais_lidas: HashMap::new(),
            vivos: Vec::new(),
            regiao: None,
            adiado: None,
            adiado_f: None,
            registros: vec![None; nl],
            listas: vec![None; nl],
            saidas: HashMap::new(),
            ajustes: HashMap::new(),
        }
    }

    // ------------------------------------------------------------------ utilidades

    fn i(&mut self, v: i64) -> Value {
        self.b.ins().iconst(I64, v)
    }

    fn q(&mut self) -> Value {
        self.b.use_var(self.vq)
    }

    /// Relê o endereço do quadro (uma função de apoio pode ter realocado a pilha da VM).
    fn recarregar(&mut self) {
        let q = self.b.ins().load(I64, self.mf, self.ctx, OFF_QUADRO);
        self.b.def_var(self.vq, q);
    }

    fn off_local(&self, l: usize) -> i32 {
        16 * l as i32
    }

    fn off_pilha(&self, d: usize) -> i32 {
        16 * (self.nl + d) as i32
    }

    fn chamar(&mut self, f: usize, args: &[Value]) -> Value {
        // uma função de apoio pode mudar listas (menos as que só liberam ou copiam valores)
        if f != h::galo_jit_soltar as usize && f != h::galo_jit_copiar as usize && f != h::galo_jit_nova_faixa as usize {
            for c in self.listas.iter_mut() {
                *c = None;
            }
        }
        let n = args.len();
        let sig = match self.sigs.get(&n) {
            Some(s) => *s,
            None => {
                let mut s = Signature::new(self.cc);
                for _ in 0..n {
                    s.params.push(AbiParam::new(I64));
                }
                s.returns.push(AbiParam::new(I64));
                let r = self.b.import_signature(s);
                self.sigs.insert(n, r);
                r
            }
        };
        let fp = self.i(f as i64);
        let c = self.b.ins().call_indirect(sig, fp, args);
        self.b.inst_results(c)[0]
    }

    fn ctx_i64(&mut self, v: i64) -> Value {
        self.i(v)
    }

    /// (tipo, conteúdo) de uma posição; uma faixa devolve os campos à caixa.
    fn par(&mut self, e: Ent) -> (Value, Value) {
        match e {
            Ent::Int(v) => (self.i(et::INT), v),
            Ent::Dec(f) => {
                let p = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
                (self.i(et::DEC), p)
            }
            Ent::Bool(b) => {
                let p = self.b.ins().uextend(I64, b);
                (self.i(et::BOOL), p)
            }
            Ent::Nulo => {
                let z = self.i(0);
                (self.i(et::NULO), z)
            }
            Ent::Val { tag, pay, .. } => (tag, pay),
            Ent::Faixa(d) => {
                // a faixa só vive em registradores: a caixa do iterador é criada agora
                let a = self.b.use_var(self.fa[d]);
                let f = self.b.use_var(self.ff[d]);
                let p = self.b.use_var(self.fp[d]);
                let z = self.b.use_var(self.fz[d]);
                let z64 = self.b.ins().uextend(I64, z);
                let c = self.chamar(h::galo_jit_nova_faixa as usize, &[a, f, p, z64]);
                (self.i(et::ITER), c)
            }
        }
    }

    /// Executa `f` só quando `cond` (I8) é verdadeiro.
    fn se(&mut self, cond: Value, f: impl FnOnce(&mut Self)) {
        let sim = self.b.create_block();
        let fim = self.b.create_block();
        self.b.ins().brif(cond, sim, &[], fim, &[]);
        self.b.switch_to_block(sim);
        f(self);
        self.b.ins().jump(fim, &[]);
        self.b.switch_to_block(fim);
    }

    /// Libera um par que pode ser dono de memória (tipo > TRIVIAL).
    fn soltar_par(&mut self, tag: Value, pay: Value) {
        // contagem de referências em linha: só a última referência (ou um iterador, que é uma
        // caixa) chama a função de apoio, que libera de verdade
        let nao_trivial = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, tag, et::TRIVIAL);
        let bheap = self.b.create_block();
        let fim = self.b.create_block();
        let bliberar = self.b.create_block();
        let bdec = self.b.create_block();
        self.b.ins().brif(nao_trivial, bheap, &[], fim, &[]);
        self.b.switch_to_block(bheap);
        let mf = MemFlagsData::new();
        let iter = self.b.ins().icmp_imm_s(IntCC::Equal, tag, et::ITER);
        let bconta = self.b.create_block();
        self.b.ins().brif(iter, bliberar, &[], bconta, &[]);
        self.b.switch_to_block(bconta);
        let forte = self.b.ins().load(I64, mf, pay, 0);
        let ultima = self.b.ins().icmp_imm_s(IntCC::Equal, forte, 1);
        self.b.ins().brif(ultima, bliberar, &[], bdec, &[]);
        self.b.switch_to_block(bdec);
        let forte1 = self.b.ins().iadd_imm_s(forte, -1);
        self.b.ins().store(mf, forte1, pay, 0);
        self.b.ins().jump(fim, &[]);
        self.b.switch_to_block(bliberar);
        self.chamar(h::galo_jit_soltar as usize, &[tag, pay]);
        self.b.ins().jump(fim, &[]);
        self.b.switch_to_block(fim);
    }

    fn soltar(&mut self, e: Ent) {
        match e {
            Ent::Val { tag, pay, dono: true, .. } => self.soltar_par(tag, pay),
            // a faixa não tem caixa (ver `par`)
            _ => {}
        }
    }

    /// Torna dono um valor emprestado: mais uma referência em linha (um iterador, que é uma caixa
    /// e não um `Rc`, é copiado pela função de apoio, num caminho frio).
    fn possuir(&mut self, e: Ent) -> Ent {
        match e {
            Ent::Val { tag, pay, dono: false, .. } => {
                let nao_trivial = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, tag, et::TRIVIAL);
                let copia = self.b.create_block();
                let fim = self.b.create_block();
                self.b.append_block_param(fim, I64);
                self.b.ins().brif(nao_trivial, copia, &[], fim, &[BlockArg::Value(pay)]);
                self.b.switch_to_block(copia);
                let iter = self.b.ins().icmp_imm_s(IntCC::Equal, tag, et::ITER);
                let biter = self.b.create_block();
                let binc = self.b.create_block();
                self.b.ins().brif(iter, biter, &[], binc, &[]);
                self.b.switch_to_block(binc);
                let mf = MemFlagsData::new();
                let forte = self.b.ins().load(I64, mf, pay, 0);
                let forte1 = self.b.ins().iadd_imm_s(forte, 1);
                self.b.ins().store(mf, forte1, pay, 0);
                self.b.ins().jump(fim, &[BlockArg::Value(pay)]);
                self.b.switch_to_block(biter);
                self.b.set_cold_block(biter);
                let p2 = self.chamar(h::galo_jit_copiar as usize, &[tag, pay]);
                self.b.ins().jump(fim, &[BlockArg::Value(p2)]);
                self.b.switch_to_block(fim);
                let p = self.b.block_params(fim)[0];
                Ent::Val { tag, pay: p, dono: true, local: NENHUM }
            }
            outro => outro,
        }
    }

    fn gravar_par(&mut self, off: i32, tag: Value, pay: Value) {
        let q = self.q();
        self.b.ins().store(self.mf, tag, q, off);
        self.b.ins().store(self.mf, pay, q, off + 8);
    }

    /// Grava só o conteúdo de uma variável de registrador (a etiqueta de tipo já está lá).
    fn gravar_conteudo(&mut self, off: i32, t: T, l: usize) {
        let q = self.q();
        match t {
            T::Int => {
                let v = self.b.use_var(self.li[l]);
                self.b.ins().store(self.mf, v, q, off + 8);
            }
            T::Dec => {
                let v = self.b.use_var(self.lf[l]);
                self.b.ins().store(self.mf, v, q, off + 8);
            }
            T::Bool => {
                let v = self.b.use_var(self.lb[l]);
                self.b.ins().istore8(self.mf, v, q, off + 8);
            }
            _ => {}
        }
    }

    /// Grava na memória o valor de um tipo de registrador (sem posse).
    fn gravar_trivial(&mut self, off: i32, t: T, l: usize) {
        let q = self.q();
        match t {
            T::Int => {
                let tg = self.i(et::INT);
                let v = self.b.use_var(self.li[l]);
                self.b.ins().store(self.mf, tg, q, off);
                self.b.ins().store(self.mf, v, q, off + 8);
            }
            T::Dec => {
                let tg = self.i(et::DEC);
                let v = self.b.use_var(self.lf[l]);
                self.b.ins().store(self.mf, tg, q, off);
                self.b.ins().store(self.mf, v, q, off + 8);
            }
            T::Bool => {
                let tg = self.i(et::BOOL);
                let v = self.b.use_var(self.lb[l]);
                self.b.ins().store(self.mf, tg, q, off);
                self.b.ins().istore8(self.mf, v, q, off + 8);
            }
            T::Nulo => {
                let tg = self.i(et::NULO);
                self.b.ins().store(self.mf, tg, q, off);
            }
            _ => {}
        }
    }

    /// Termina o bloco atual devolvendo o quadro ao interpretador: `pc` (em u32) e a pilha.
    fn sair(&mut self, pilha: &[Ent], _k_vivos: Option<usize>, status: u32, pc: usize) {
        self.sair_bruto(pilha, pilha.len(), status, pc);
    }

    /// Saída para o interpretador: grava `pilha` nas primeiras posições da pilha de operandos (as
    /// de cima, até `altura`, já estão no quadro) e devolve `status` com `pc`. O bloco da saída é
    /// frio e sem chamadas: um empréstimo vai como está e uma faixa vai em `ctx.faixas`, e o Rust
    /// completa (`super::aplicar_ajustes`). Saídas iguais (mesmos valores SSA) usam o mesmo
    /// bloco: um valor usado nas duas domina as duas, e portanto o bloco.
    fn sair_bruto(&mut self, pilha: &[Ent], altura: usize, status: u32, pc: usize) {
        let mut chave: Vec<u64> = vec![status as u64, pc as u64, altura as u64];
        for e in pilha {
            match *e {
                Ent::Int(v) => chave.extend([1, v.as_u32() as u64]),
                Ent::Dec(v) => chave.extend([2, v.as_u32() as u64]),
                Ent::Bool(v) => chave.extend([3, v.as_u32() as u64]),
                Ent::Nulo => chave.push(4),
                Ent::Val { tag, pay, dono, .. } => chave.extend([5 + dono as u64, tag.as_u32() as u64, pay.as_u32() as u64]),
                Ent::Faixa(d) => chave.extend([7, d as u64]),
            }
        }
        if let Some(&blk) = self.saidas.get(&chave) {
            self.b.ins().jump(blk, &[]);
            return;
        }
        let blk = self.b.create_block();
        self.b.set_cold_block(blk);
        self.b.ins().jump(blk, &[]);
        self.b.switch_to_block(blk);
        self.saidas.insert(chave, blk);
        let mut lista: Vec<u32> = Vec::new();
        let mut nf = 0usize;
        for (d, &e) in pilha.iter().enumerate() {
            let off = self.off_pilha(d);
            let pos = (self.nl + d) as u32;
            match e {
                Ent::Faixa(fd) if nf < MAX_FAIXAS_SAIDA => {
                    let a = self.b.use_var(self.fa[fd]);
                    let f = self.b.use_var(self.ff[fd]);
                    let p = self.b.use_var(self.fp[fd]);
                    let z = self.b.use_var(self.fz[fd]);
                    let z64 = self.b.ins().uextend(I64, z);
                    let base = OFF_FAIXAS + 32 * nf as i32;
                    for (i, v) in [a, f, p, z64].into_iter().enumerate() {
                        self.b.ins().store(self.mf, v, self.ctx, base + 8 * i as i32);
                    }
                    lista.extend([pos, 1 + nf as u32]);
                    nf += 1;
                }
                Ent::Val { tag, pay, dono: false, .. } => {
                    self.gravar_par(off, tag, pay);
                    lista.extend([pos, 0]);
                }
                e => {
                    // (uma faixa além das que cabem em `ctx.faixas` ganha a caixa aqui)
                    let (tag, pay) = self.par(e);
                    self.gravar_par(off, tag, pay);
                }
            }
        }
        let aj = if lista.is_empty() {
            0
        } else {
            let mut v = vec![(lista.len() / 2) as u32];
            v.extend(lista);
            let b = self.ajustes.entry(v.clone()).or_insert_with(|| v.into_boxed_slice());
            b.as_ptr() as i64
        };
        let ajv = self.i(aj);
        self.b.ins().store(self.mf, ajv, self.ctx, OFF_AJUSTE);
        let pcv = self.i(pc as i64);
        let alt = self.i(altura as i64);
        self.b.ins().store(self.mf, pcv, self.ctx, OFF_PC);
        self.b.ins().store(self.mf, alt, self.ctx, OFF_ALTURA);
        let s = self.b.ins().iconst(I32, status as i64);
        self.b.ins().return_(&[s]);
    }

    /// Se `cond`, sai para o interpretador na instrução `k` (antes de executá-la) com `antes`; dentro
    /// de um trecho puro, sai no começo do trecho (o interpretador o refaz).
    fn sair_se(&mut self, cond: Value, k: usize, antes: &[Ent]) {
        let (k, antes) = match &self.regiao {
            Some((r, p)) => (*r, p.clone()),
            None => (k, antes.to_vec()),
        };
        let sai = self.b.create_block();
        let segue = self.b.create_block();
        self.b.ins().brif(cond, sai, &[], segue, &[]);
        self.b.switch_to_block(sai);
        self.sair(&antes, Some(k), SAIU, 2 * k);
        self.b.switch_to_block(segue);
    }

    /// Conferência que pode esperar o fim do trecho puro (estouro, resultado não finito): o valor
    /// errado só circula em contas sem efeito até lá, e a saída refaz o trecho no interpretador.
    fn adiar(&mut self, cond: Value, k: usize, antes: &[Ent]) {
        if self.regiao.is_none() {
            self.sair_se(cond, k, antes);
            return;
        }
        self.adiado = Some(match self.adiado {
            Some(a) => self.b.ins().bor(a, cond),
            None => cond,
        });
    }

    /// Fecha o trecho puro: confere o que foi adiado.
    fn fechar_regiao(&mut self) {
        if let Some(f) = self.adiado_f.take() {
            let nao = self.b.ins().fcmp(FloatCC::Unordered, f, f);
            self.adiado = Some(match self.adiado {
                Some(a) => self.b.ins().bor(a, nao),
                None => nao,
            });
        }
        if let Some(c) = self.adiado.take() {
            if let Some((r, p)) = self.regiao.clone() {
                let sai = self.b.create_block();
                let segue = self.b.create_block();
                self.b.ins().brif(c, sai, &[], segue, &[]);
                self.b.switch_to_block(sai);
                self.sair(&p, Some(r), SAIU, 2 * r);
                self.b.switch_to_block(segue);
            }
        }
        self.regiao = None;
    }

    /// A instrução `k` pode entrar num trecho puro: só lê e calcula com tipos conhecidos (refazê-la
    /// não muda nada), sem tocar no que já estava na pilha a não ser números.
    fn instrucao_pura(&self, k: usize) -> bool {
        use op::*;
        let (o, a) = self.an.ops[k];
        let n = self.pilha.len();
        let tipado = |e: &Ent| matches!(e, Ent::Int(_) | Ent::Dec(_));
        match o {
            NOP | LOAD_LOCAL => true,
            CONST => matches!(self.co.consts.get(a as usize), Some(Const::V(_))),
            ADD | SUB | MUL | DIV | IDIV | MOD | LT | LE | GT | GE | EQ | NE => {
                n >= 2 && tipado(&self.pilha[n - 1]) && tipado(&self.pilha[n - 2]) && {
                    let t = tipo_binario(o, tipo_de(self.pilha[n - 2]), tipo_de(self.pilha[n - 1]));
                    matches!(t, T::Int | T::Dec | T::Bool)
                }
            }
            NEG | POS => n >= 1 && tipado(&self.pilha[n - 1]),
            NOT => n >= 1 && matches!(self.pilha[n - 1], Ent::Bool(_)),
            GET_FIELD => {
                // campo de registro numa variável, com o tipo do valor suposto (camada 2)
                let (id, i) = self.co.cache_campo(k).get();
                self.camada >= 2
                    && n >= 1
                    && matches!(self.pilha[n - 1], Ent::Val { dono: false, local, .. } if local != NENHUM)
                    && id != 0
                    && i & crate::vm::CACHE_METODO == 0
                    && super::layout_objetos().is_some()
                    && matches!(self.an.especulado[k], T::Int | T::Dec | T::Bool)
            }
            _ => false,
        }
    }

    /// Se o status `st` (I64) de uma função de apoio não for zero, termina com erro na
    /// instrução `k` (a pilha virtual atual já sem os operandos da instrução).
    fn erro_se(&mut self, st: Value, k: usize) {
        let err = self.b.create_block();
        let segue = self.b.create_block();
        self.b.ins().brif(st, err, &[], segue, &[]);
        self.b.switch_to_block(err);
        let p = self.pilha.clone();
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&p, vivos, k);
        self.b.switch_to_block(segue);
    }

    fn sair_erro(&mut self, pilha: &[Ent], vivos: Option<usize>, k: usize) {
        // sem `tente` na função, o quadro todo é descartado: as variáveis não precisam voltar
        let _ = vivos;
        self.sair_bruto(pilha, pilha.len(), ERRO, 2 * k + 2);
    }

    fn tmp(&mut self, i: i32) -> Ent {
        let tag = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 16 * i);
        let pay = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 16 * i + 8);
        Ent::Val { tag, pay, dono: true, local: NENHUM }
    }

    fn tmp_bool(&mut self) -> Value {
        self.b.ins().load(I8, self.mf, self.ctx, OFF_TMP + 8)
    }

    /// Entrega um valor (tornado dono) à função de apoio pelo `ctx.arg`.
    fn entregar(&mut self, e: Ent) {
        let e = self.possuir(e);
        let (tag, pay) = self.par(e);
        self.b.ins().store(self.mf, tag, self.ctx, OFF_ARG);
        self.b.ins().store(self.mf, pay, self.ctx, OFF_ARG + 8);
    }

    fn pop(&mut self) -> R<Ent> {
        self.pilha.pop().ok_or(Recusa)
    }

    /// Valor inteiro de uma posição: inteiro conhecido, ou `Val` conferido na execução (se não for
    /// inteiro, sai para o interpretador na instrução `k` com `antes`).
    fn inteiro(&mut self, e: Ent, k: usize, antes: &[Ent]) -> R<Value> {
        match e {
            Ent::Int(v) => Ok(v),
            Ent::Val { tag, pay, .. } => {
                let nao = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, et::INT);
                self.sair_se(nao, k, antes);
                Ok(pay)
            }
            _ => Err(Recusa),
        }
    }

    // ------------------------------------------------------------------ blocos

    fn tudo(&mut self) -> R<()> {
        let an = self.an;
        for k in 0..an.n {
            if an.lider[k] && an.estado[k].is_some() {
                self.blocos[k] = Some(self.b.create_block());
            }
        }
        // entrada: escolhe pelo número da entrada
        self.recarregar();
        let entrada_val = {
            let blk = self.b.current_block().unwrap();
            self.b.block_params(blk)[1]
        };
        let recusa = self.b.create_block();
        let mut sw = Switch::new();
        let mut stubs = Vec::new();
        for (i, &k) in an.entradas.iter().enumerate() {
            if an.estado[k].is_some() {
                let s = self.b.create_block();
                sw.set_entry(i as u128, s);
                stubs.push((s, k));
            }
        }
        sw.emit(&mut self.b, entrada_val, recusa);
        self.b.switch_to_block(recusa);
        let r = self.b.ins().iconst(I32, NAO_ENTROU as i64);
        self.b.ins().return_(&[r]);
        for (s, k) in stubs {
            self.b.switch_to_block(s);
            if k == 0 && self.camada == 1 {
                self.contar_volta();
            }
            self.entrada(k, recusa)?;
        }
        for k in 0..an.n {
            if let Some(blk) = self.blocos[k] {
                self.b.switch_to_block(blk);
                self.iniciar_bloco(k);
                self.regiao = None;
                self.adiado = None;
                self.adiado_f = None;
                let mut j = k;
                loop {
                    if self.instrucao_pura(j) {
                        if self.regiao.is_none() {
                            self.regiao = Some((j, self.pilha.clone()));
                        }
                    } else {
                        self.fechar_regiao();
                    }
                    let fim = match self.instr(j) {
                        Ok(f) => f,
                        Err(r) => {
                            if super::relatorio::detalhar() {
                                let o = self.an.ops[j].0 as usize;
                                eprintln!("jit: não gerou a instrução {} ({})", j, op::NOMES.get(o).copied().unwrap_or("?"));
                            }
                            return Err(r);
                        }
                    };
                    if fim {
                        break;
                    }
                    j += 1;
                    if j >= an.n {
                        return Err(Recusa);
                    }
                    if an.lider[j] {
                        self.fechar_regiao();
                        self.ir_para(j)?;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Bloco de entrada para a instrução `k`: confere os tipos no quadro e carrega os valores.
    fn entrada(&mut self, k: usize, recusa: Block) -> R<()> {
        let est = self.an.estado[k].clone().ok_or(Recusa)?;
        // caixas de faixas lidas para registradores: liberadas depois de todas as conferências
        let mut caixas: Vec<Value> = Vec::new();
        let conferir = |g: &mut Self, off: i32, esperado: i64| {
            let q = g.q();
            let t = g.b.ins().load(I64, g.mf, q, off);
            let difere = g.b.ins().icmp_imm_s(IntCC::NotEqual, t, esperado);
            let ok = g.b.create_block();
            g.b.ins().brif(difere, recusa, &[], ok, &[]);
            g.b.switch_to_block(ok);
        };
        for l in 0..self.nl {
            let off = self.off_local(l);
            if est.triv[l] && !est.locais[l].registrador() {
                // o interpretador pode ter gravado qualquer coisa: confere que é trivial
                let q = self.q();
                let t = self.b.ins().load(I64, self.mf, q, off);
                let dono = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, t, et::TRIVIAL);
                let ok = self.b.create_block();
                self.b.ins().brif(dono, recusa, &[], ok, &[]);
                self.b.switch_to_block(ok);
            }
            match est.locais[l] {
                T::Int => {
                    conferir(self, off, et::INT);
                    let q = self.q();
                    let v = self.b.ins().load(I64, self.mf, q, off + 8);
                    self.b.def_var(self.li[l], v);
                }
                T::Dec => {
                    conferir(self, off, et::DEC);
                    let q = self.q();
                    let v = self.b.ins().load(F64, self.mf, q, off + 8);
                    self.b.def_var(self.lf[l], v);
                }
                T::Bool => {
                    conferir(self, off, et::BOOL);
                    let q = self.q();
                    let v = self.b.ins().load(I8, self.mf, q, off + 8);
                    self.b.def_var(self.lb[l], v);
                }
                T::Nulo => conferir(self, off, et::NULO),
                T::Faixa => return Err(Recusa),
                _ => {}
            }
        }
        for (d, t) in est.pilha.iter().enumerate() {
            let off = self.off_pilha(d);
            match t {
                T::Int => {
                    conferir(self, off, et::INT);
                    let q = self.q();
                    let v = self.b.ins().load(I64, self.mf, q, off + 8);
                    self.b.def_var(self.si[d], v);
                }
                T::Dec => {
                    conferir(self, off, et::DEC);
                    let q = self.q();
                    let v = self.b.ins().load(F64, self.mf, q, off + 8);
                    self.b.def_var(self.sf[d], v);
                }
                T::Bool => {
                    conferir(self, off, et::BOOL);
                    let q = self.q();
                    let v = self.b.ins().load(I8, self.mf, q, off + 8);
                    self.b.def_var(self.sb[d], v);
                }
                T::Nulo => conferir(self, off, et::NULO),
                T::Faixa => {
                    conferir(self, off, et::ITER);
                    let q = self.q();
                    let c = self.b.ins().load(I64, self.mf, q, off + 8);
                    // a caixa precisa ser uma faixa (variante 0 do Iterador)
                    let var = self.b.ins().load(I64, self.mf, c, 0);
                    let ok = self.b.create_block();
                    self.b.ins().brif(var, recusa, &[], ok, &[]);
                    self.b.switch_to_block(ok);
                    let a = self.b.ins().load(I64, self.mf, c, 8);
                    let f = self.b.ins().load(I64, self.mf, c, 16);
                    let p = self.b.ins().load(I64, self.mf, c, 24);
                    let z = self.b.ins().load(I8, self.mf, c, 32);
                    caixas.push(c);
                    self.b.def_var(self.fa[d], a);
                    self.b.def_var(self.ff[d], f);
                    self.b.def_var(self.fp[d], p);
                    self.b.def_var(self.fz[d], z);
                }
                T::Val | T::Nada => {
                    let q = self.q();
                    let tag = self.b.ins().load(I64, self.mf, q, off);
                    let pay = self.b.ins().load(I64, self.mf, q, off + 8);
                    self.b.def_var(self.st[d], tag);
                    self.b.def_var(self.sp[d], pay);
                }
            }
        }
        let t17 = self.i(et::ITER);
        for c in caixas {
            self.chamar(h::galo_jit_soltar as usize, &[t17, c]);
        }
        let blk = self.blocos[k].ok_or(Recusa)?;
        self.b.ins().jump(blk, &[]);
        Ok(())
    }

    fn iniciar_bloco(&mut self, k: usize) {
        for r in self.registros.iter_mut() {
            *r = None;
        }
        for c in self.listas.iter_mut() {
            *c = None;
        }
        let est = self.an.estado[k].as_ref().unwrap();
        self.tipos = est.locais.clone();
        self.triv = est.triv.clone();
        let tipos_pilha = est.pilha.clone();
        self.pilha = Vec::with_capacity(tipos_pilha.len());
        for (d, t) in tipos_pilha.iter().enumerate() {
            let e = match t {
                T::Int => Ent::Int(self.b.use_var(self.si[d])),
                T::Dec => Ent::Dec(self.b.use_var(self.sf[d])),
                T::Bool => Ent::Bool(self.b.use_var(self.sb[d])),
                T::Nulo => Ent::Nulo,
                T::Faixa => Ent::Faixa(d),
                T::Val | T::Nada => {
                    let tag = self.b.use_var(self.st[d]);
                    let pay = self.b.use_var(self.sp[d]);
                    Ent::Val { tag, pay, dono: true, local: NENHUM }
                }
            };
            self.pilha.push(e);
        }
    }

    /// Salta para o bloco da instrução `k`, convertendo o estado atual no esperado lá.
    fn ir_para(&mut self, k: usize) -> R<()> {
        let alvo = self.an.estado[k].clone().ok_or(Recusa)?;
        let blk = self.blocos[k].ok_or(Recusa)?;
        if alvo.pilha.len() != self.pilha.len() {
            return Err(Recusa);
        }
        for l in 0..self.nl {
            let ta = alvo.locais[l];
            let t = self.tipos[l];
            if ta == T::Nada || ta == t {
                continue;
            }
            if ta == T::Val && t.registrador() {
                // o quadro já tem o valor (gravado a cada atribuição)
            } else if ta == T::Val && t == T::Nada {
                // morta aqui e viva lá não acontece; a memória tem um valor válido
            } else {
                return Err(Recusa);
            }
        }
        for d in 0..self.pilha.len() {
            let e = self.pilha[d];
            match (e, alvo.pilha[d]) {
                (Ent::Int(v), T::Int) => self.b.def_var(self.si[d], v),
                (Ent::Dec(v), T::Dec) => self.b.def_var(self.sf[d], v),
                (Ent::Bool(v), T::Bool) => self.b.def_var(self.sb[d], v),
                (Ent::Nulo, T::Nulo) => {}
                (Ent::Faixa(d2), T::Faixa) if d2 == d => {}
                (e, T::Val) | (e, T::Nada) => {
                    let e = self.possuir(e);
                    let (tag, pay) = self.par(e);
                    self.b.def_var(self.st[d], tag);
                    self.b.def_var(self.sp[d], pay);
                }
                _ => return Err(Recusa),
            }
        }
        self.b.ins().jump(blk, &[]);
        Ok(())
    }

    /// Desvio condicional: `cond` verdadeiro vai para `k_sim` com `pilha_sim`, falso para `k_nao`.
    fn desviar(&mut self, cond: Value, k_sim: usize, pilha_sim: Vec<Ent>, k_nao: usize, pilha_nao: Vec<Ent>) -> R<()> {
        let bs = self.b.create_block();
        let bn = self.b.create_block();
        self.b.ins().brif(cond, bs, &[], bn, &[]);
        let tipos = self.tipos.clone();
        self.b.switch_to_block(bs);
        self.pilha = pilha_sim;
        self.ir_para(k_sim)?;
        self.b.switch_to_block(bn);
        self.tipos = tipos;
        self.pilha = pilha_nao;
        self.ir_para(k_nao)
    }

    // ------------------------------------------------------------------ instruções

    /// Gera a instrução `k`; devolve se ela terminou o bloco.
    fn instr(&mut self, k: usize) -> R<bool> {
        use op::*;
        let (o, a) = self.an.ops[k];
        let au = a as usize;
        if !super::analise::suportada(o) || self.an.fora[k] {
            let p = self.pilha.clone();
            self.sair(&p, Some(k), SAIU, 2 * k);
            return Ok(true);
        }
        match o {
            NOP => {}
            CONST => {
                let e = match self.co.consts.get(au) {
                    Some(Const::V(v)) => match v {
                        crate::valores::Valor::Nulo => Ent::Nulo,
                        crate::valores::Valor::Bool(x) => Ent::Bool(self.b.ins().iconst(I8, *x as i64)),
                        crate::valores::Valor::Int(x) => Ent::Int(self.i(*x)),
                        crate::valores::Valor::Dec(x) => Ent::Dec(self.b.ins().f64const(*x)),
                        outro => {
                            // SAFETY: as constantes vivem enquanto o código vive
                            let w: [u64; 2] = unsafe { std::mem::transmute_copy(outro) };
                            let tag = self.i(w[0] as i64);
                            let pay = self.i(w[1] as i64);
                            Ent::Val { tag, pay, dono: false, local: NENHUM }
                        }
                    },
                    _ => return Err(Recusa),
                };
                self.pilha.push(e);
            }
            POP => {
                let e = self.pop()?;
                self.soltar(e);
            }
            DUP => {
                let e = *self.pilha.last().ok_or(Recusa)?;
                let c = match e {
                    Ent::Val { tag, pay, dono: true, .. } => self.possuir(Ent::Val { tag, pay, dono: false, local: NENHUM }),
                    Ent::Faixa(_) => return Err(Recusa),
                    outro => outro,
                };
                self.pilha.push(c);
            }
            LOAD_LOCAL => {
                let l = au;
                let e = match self.tipos[l] {
                    T::Int => Ent::Int(self.b.use_var(self.li[l])),
                    T::Dec => Ent::Dec(self.b.use_var(self.lf[l])),
                    T::Bool => Ent::Bool(self.b.use_var(self.lb[l])),
                    T::Nulo => Ent::Nulo,
                    _ => {
                        let q = self.q();
                        let off = self.off_local(l);
                        let tag = self.b.ins().load(I64, self.mf, q, off);
                        let pay = self.b.ins().load(I64, self.mf, q, off + 8);
                        Ent::Val { tag, pay, dono: false, local: l as u32 }
                    }
                };
                self.pilha.push(e);
            }
            STORE_LOCAL => self.store_local(au)?,
            LOAD_GLOBAL => self.global(k, au)?,
            STORE_GLOBAL => {
                let v = self.pop()?;
                self.entregar(v);
                let ai = self.i(a as i64);
                let st = self.chamar(h::galo_jit_por_global as usize, &[self.ctx, ai]);
                self.recarregar();
                self.erro_se(st, k);
            }
            ADD | SUB | MUL | DIV | IDIV | MOD | POW => self.aritmetica(k, o)?,
            EQ | NE | LT | LE | GT | GE | IN => self.comparacao(k, o)?,
            NEG | POS => {
                let antes = self.pilha.clone();
                let e = self.pop()?;
                let r = match (o, e) {
                    (NEG, Ent::Int(v)) => {
                        let z = self.i(0);
                        let (r, of) = self.b.ins().ssub_overflow(z, v);
                        self.adiar(of, k, &antes);
                        Ent::Int(r)
                    }
                    (NEG, Ent::Dec(v)) => Ent::Dec(self.b.ins().fneg(v)),
                    (POS, Ent::Int(_)) | (POS, Ent::Dec(_)) => e,
                    _ => {
                        let (tag, pay) = self.par(e);
                        let oi = self.i(o as i64);
                        let st = self.chamar(h::galo_jit_unario as usize, &[self.ctx, oi, tag, pay]);
                        self.recarregar();
                        self.soltar(e);
                        self.erro_se(st, k);
                        self.tmp(0)
                    }
                };
                self.pilha.push(r);
            }
            NOT => {
                let e = self.pop()?;
                let b = self.booleano(e, k, 3)?;
                let r = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0);
                self.pilha.push(Ent::Bool(r));
            }
            CHECK_BOOL => {
                let e = self.pop()?;
                let ctxo = if a == 2 { 2 } else { 1 };
                let b = self.booleano(e, k, ctxo)?;
                self.pilha.push(Ent::Bool(b));
            }
            ARG_MISSING => {
                let ai = self.i(a as i64);
                let r = self.chamar(h::galo_jit_arg_falta as usize, &[self.ctx, ai]);
                let b = self.b.ins().ireduce(I8, r);
                self.pilha.push(Ent::Bool(b));
            }
            JUMP => {
                let alvo = au / 2;
                if alvo <= k {
                    // volta de laço: confere Ctrl+C e coleta pendente (o interpretador trata)
                    let end = crate::interrupcao::endereco_atencao() as i64;
                    let ea = self.i(end);
                    let at = self.b.ins().load(I8, MemFlagsData::new(), ea, 0);
                    let sai = self.b.create_block();
                    let segue = self.b.create_block();
                    self.b.ins().brif(at, sai, &[], segue, &[]);
                    self.b.switch_to_block(sai);
                    let p = self.pilha.clone();
                    self.sair(&p, Some(alvo), SAIU, 2 * alvo);
                    self.b.switch_to_block(segue);
                    if self.camada == 1 {
                        // camada 1: no limite de voltas, volta ao interpretador, que recompila
                        let lim = self.contar_volta();
                        let sai = self.b.create_block();
                        let segue = self.b.create_block();
                        self.b.ins().brif(lim, sai, &[], segue, &[]);
                        self.b.switch_to_block(sai);
                        let p = self.pilha.clone();
                        self.sair(&p, Some(alvo), SAIU, 2 * alvo);
                        self.b.switch_to_block(segue);
                    }
                }
                self.ir_para(alvo)?;
                return Ok(true);
            }
            JUMP_IF_FALSE => {
                let e = self.pop()?;
                let b = self.booleano(e, k, 0)?;
                let p = self.pilha.clone();
                self.desviar(b, k + 1, p.clone(), au / 2, p)?;
                return Ok(true);
            }
            JUMP_IF_FALSE_KEEP | JUMP_IF_TRUE_KEEP => {
                let e = self.pop()?;
                let ctxo = if o == JUMP_IF_FALSE_KEEP { 1 } else { 2 };
                let b = self.booleano(e, k, ctxo)?;
                let fica = self.pilha.clone();
                let mut salta = fica.clone();
                salta.push(Ent::Bool(b));
                if o == JUMP_IF_FALSE_KEEP {
                    self.desviar(b, k + 1, fica, au / 2, salta)?;
                } else {
                    self.desviar(b, au / 2, salta, k + 1, fica)?;
                }
                return Ok(true);
            }
            INDEX => self.indice(k)?,
            STORE_INDEX => self.por_indice(k)?,
            GET_FIELD => self.campo(k)?,
            SET_FIELD => self.por_campo(k)?,
            CALL => return self.chamada(k, au),
            RETURN => {
                if self.co.return_type.is_some() {
                    // o tipo do retorno é conferido pelo interpretador
                    let p = self.pilha.clone();
                    self.sair(&p, Some(k), SAIU, 2 * k);
                    return Ok(true);
                }
                let v = self.pop()?;
                let v = self.possuir(v);
                // o resto da pilha (iteradores de laços abertos...) é liberado; as variáveis
                // ficam no quadro, que quem chamou desempilha
                let resto = std::mem::take(&mut self.pilha);
                for e in resto.into_iter().rev() {
                    self.soltar(e);
                }
                let (tag, pay) = self.par(v);
                self.b.ins().store(self.mf, tag, self.ctx, OFF_TMP);
                self.b.ins().store(self.mf, pay, self.ctx, OFF_TMP + 8);
                let zero = self.i(0);
                let pcv = self.i(2 * k as i64 + 2);
                self.b.ins().store(self.mf, pcv, self.ctx, OFF_PC);
                self.b.ins().store(self.mf, zero, self.ctx, OFF_ALTURA);
                let s = self.b.ins().iconst(I32, RETORNOU as i64);
                self.b.ins().return_(&[s]);
                return Ok(true);
            }
            BUILD_LIST | BUILD_STRING | PRINT | NEW_RECORD | BUILD_MAP => {
                let n = match o {
                    NEW_RECORD => au + 1,
                    BUILD_MAP => 2 * au,
                    _ => au,
                };
                if self.pilha.len() < n {
                    return Err(Recusa);
                }
                let d0 = self.pilha.len() - n;
                // os valores vão para a memória da pilha, onde a função de apoio os consome
                for d in d0..self.pilha.len() {
                    let e = self.possuir(self.pilha[d]);
                    let (tag, pay) = self.par(e);
                    let off = self.off_pilha(d);
                    self.gravar_par(off, tag, pay);
                }
                self.pilha.truncate(d0);
                let f = match o {
                    BUILD_LIST => h::galo_jit_lista as usize,
                    BUILD_STRING => h::galo_jit_texto as usize,
                    PRINT => h::galo_jit_mostrar as usize,
                    BUILD_MAP => h::galo_jit_mapa as usize,
                    _ => h::galo_jit_registro as usize,
                };
                let dv = self.i(d0 as i64);
                let nv = self.i(au as i64);
                let st = self.chamar(f, &[self.ctx, dv, nv]);
                self.recarregar();
                self.erro_se(st, k);
                if o != PRINT {
                    let r = self.tmp(0);
                    self.pilha.push(r);
                }
            }
            LOAD_CELL | LOAD_FREE => {
                let kind = self.i(if o == LOAD_CELL { 0 } else { 1 });
                let ai = self.i(a as i64);
                let st = self.chamar(h::galo_jit_celula as usize, &[self.ctx, kind, ai]);
                self.recarregar();
                self.erro_se(st, k);
                let r = self.tmp(0);
                let r = self.perfilar(k, r);
                self.pilha.push(r);
            }
            STORE_CELL | STORE_FREE => {
                let v = self.pop()?;
                self.entregar(v);
                let kind = self.i(if o == STORE_CELL { 0 } else { 1 });
                let ai = self.i(a as i64);
                let st = self.chamar(h::galo_jit_por_celula as usize, &[self.ctx, kind, ai]);
                self.recarregar();
                self.erro_se(st, k);
            }
            CHECK_TYPE => {
                let e = self.pop()?;
                let (tag, pay) = self.par(e);
                let ai = self.i(a as i64);
                let st = self.chamar(h::galo_jit_tipo as usize, &[self.ctx, ai, tag, pay]);
                self.recarregar();
                self.soltar(e);
                self.erro_se(st, k);
                let r = self.tmp(0);
                self.pilha.push(r);
            }
            ITER_PREPARE => {
                let e = self.pop()?;
                let (tag, pay) = self.par(e);
                let ai = self.i(a as i64);
                let st = self.chamar(h::galo_jit_iterador as usize, &[self.ctx, ai, tag, pay]);
                self.recarregar();
                self.soltar(e);
                self.erro_se(st, k);
                let r = self.tmp(0);
                self.pilha.push(r);
            }
            RANGE_PREPARE => self.faixa(k, a != 0)?,
            REPEAT_PREPARE => self.repita(k)?,
            FOR_ITER | FOR_ITER2 => {
                self.proximo(k, o == FOR_ITER2, au / 2)?;
                return Ok(true);
            }
            _ => return Err(Recusa),
        }
        Ok(false)
    }

    /// LOAD_GLOBAL: lê direto do vetor de globais quando o quadro usa a mesma ligação da
    /// compilação (e a global tem valor); senão, pela função de apoio.
    fn global(&mut self, k: usize, arg: usize) -> R<()> {
        if let Some(()) = self.global_intrinseca(k, arg) {
            return Ok(());
        }
        if let Some(()) = self.global_emprestada(k, arg) {
            return Ok(());
        }
        let fim = self.b.create_block();
        self.b.append_block_param(fim, I64);
        self.b.append_block_param(fim, I64);
        let lento = self.b.create_block();
        if let Some(&slot) = self.lig.slots.get(arg) {
            let lig_ptr = self.lig as *const crate::bytecode::Ligacao as i64;
            let g_ptr = std::rc::Rc::as_ptr(&self.lig.globais) as i64;
            let off_buf = std::mem::offset_of!(crate::valores::Globais, buf) as i32;
            let cl = self.b.ins().load(I64, self.mf, self.ctx, OFF_LIG);
            let mesma = self.b.ins().icmp_imm_s(IntCC::Equal, cl, lig_ptr);
            let rapido = self.b.create_block();
            self.b.ins().brif(mesma, rapido, &[], lento, &[]);
            self.b.switch_to_block(rapido);
            let gp = self.i(g_ptr);
            let buf = self.b.ins().load(I64, MemFlagsData::new(), gp, off_buf);
            let off = 16 * slot as i32;
            let tag = self.b.ins().load(I64, MemFlagsData::new(), buf, off);
            let pay = self.b.ins().load(I64, MemFlagsData::new(), buf, off + 8);
            // SemValor (função interna ou ainda sem valor) e iteradores: pela função de apoio
            let sem = self.b.ins().icmp_imm_s(IntCC::Equal, tag, crate::jit::etiqueta::TRIVIAL);
            let iter = self.b.ins().icmp_imm_s(IntCC::Equal, tag, et::ITER);
            let raro = self.b.ins().bor(sem, iter);
            let comum = self.b.create_block();
            self.b.ins().brif(raro, lento, &[], comum, &[]);
            self.b.switch_to_block(comum);
            // mais uma referência (a contagem fica no começo do bloco do Rc)
            let conta = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, tag, et::TRIVIAL);
            let inc = self.b.create_block();
            self.b.ins().brif(conta, inc, &[], fim, &[BlockArg::Value(tag), BlockArg::Value(pay)]);
            self.b.switch_to_block(inc);
            let forte = self.b.ins().load(I64, MemFlagsData::new(), pay, 0);
            let forte1 = self.b.ins().iadd_imm_s(forte, 1);
            self.b.ins().store(MemFlagsData::new(), forte1, pay, 0);
            self.b.ins().jump(fim, &[BlockArg::Value(tag), BlockArg::Value(pay)]);
        } else {
            self.b.ins().jump(lento, &[]);
        }
        self.b.switch_to_block(lento);
        let ai = self.i(arg as i64);
        let st = self.chamar(h::galo_jit_global as usize, &[self.ctx, ai]);
        self.recarregar();
        self.erro_se(st, k);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let p = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
        self.b.switch_to_block(fim);
        let tag = self.b.block_params(fim)[0];
        let pay = self.b.block_params(fim)[1];
        self.globais_lidas.insert(pay, arg);
        let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
        self.pilha.push(e);
        Ok(())
    }

    /// Camada 2: LOAD_GLOBAL de uma função (vista na compilação) que vai ser chamada logo adiante,
    /// sem nada no meio que possa mudar globais (`chamada_segura`): lida emprestada, sem mexer na
    /// contagem de referências (a global a mantém viva até a chamada). Outra ligação ou outra
    /// coisa na global sai para o interpretador e conta como falha (a próxima compilação lê do
    /// jeito comum).
    fn global_emprestada(&mut self, k: usize, arg: usize) -> Option<()> {
        if self.camada < 2 || self.an.lento_visto(k) || !self.chamada_segura(k) {
            return None;
        }
        let slot = *self.lig.slots.get(arg)?;
        if !matches!(self.lig.globais.ler(slot), crate::valores::Valor::Funcao(_)) {
            return None;
        }
        let lig_ptr = self.lig as *const crate::bytecode::Ligacao as i64;
        let g_ptr = std::rc::Rc::as_ptr(&self.lig.globais) as i64;
        let off_buf = std::mem::offset_of!(crate::valores::Globais, buf) as i32;
        let antes = self.pilha.clone();
        let cl = self.b.ins().load(I64, self.mf, self.ctx, OFF_LIG);
        let outra = self.b.ins().icmp_imm_s(IntCC::NotEqual, cl, lig_ptr);
        let gp = self.i(g_ptr);
        let buf = self.b.ins().load(I64, MemFlagsData::new(), gp, off_buf);
        let tag = self.b.ins().load(I64, MemFlagsData::new(), buf, 16 * slot as i32);
        let pay = self.b.ins().load(I64, MemFlagsData::new(), buf, 16 * slot as i32 + 8);
        let nao_fun = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, et::FUNCAO);
        let ruim = self.b.ins().bor(outra, nao_fun);
        let falha = self.b.create_block();
        let segue = self.b.create_block();
        self.b.ins().brif(ruim, falha, &[], segue, &[]);
        self.b.switch_to_block(falha);
        self.b.set_cold_block(falha);
        self.lento_vira_saida(k, &antes);
        self.b.switch_to_block(segue);
        self.globais_lidas.insert(pay, arg);
        self.pilha.push(Ent::Val { tag, pay, dono: false, local: NENHUM });
        Some(())
    }

    /// Do LOAD_GLOBAL em `k` até a CALL que chama o valor lido, um trecho reto só com leituras e
    /// contas (nada que rode código GALO ou mude globais).
    fn chamada_segura(&self, k: usize) -> bool {
        use op::*;
        // valores da posição da função para cima
        let mut alt: i64 = 1;
        for j in k + 1..self.an.n.min(k + 48) {
            if self.an.lider[j] {
                return false;
            }
            let (o, a) = self.an.ops[j];
            match o {
                CONST | LOAD_LOCAL | LOAD_GLOBAL => alt += 1,
                ADD | SUB | MUL | DIV | IDIV | MOD | EQ | NE | LT | LE | GT | GE | INDEX => alt -= 1,
                NOP | NEG | POS | NOT | GET_FIELD => {}
                CALL => return alt == 1 + a as i64,
                _ => return false,
            }
            if alt < 1 {
                return false;
            }
        }
        false
    }

    /// LOAD_GLOBAL de uma função interna conhecida (`raiz`) que nenhuma global esconde: confere na
    /// execução (senão sai para o interpretador) e empilha a função como constante reconhecida.
    fn global_intrinseca(&mut self, k: usize, arg: usize) -> Option<()> {
        if !global_e_raiz(self.lig, arg) {
            return None;
        }
        let slot = *self.lig.slots.get(arg)?;
        let nat = self.lig.internas.get(arg)?.as_ref()?;
        let w: [u64; 2] = unsafe { std::mem::transmute_copy(nat) };
        let lig_ptr = self.lig as *const crate::bytecode::Ligacao as i64;
        let g_ptr = std::rc::Rc::as_ptr(&self.lig.globais) as i64;
        let off_buf = std::mem::offset_of!(crate::valores::Globais, buf) as i32;
        let antes = self.pilha.clone();
        let cl = self.b.ins().load(I64, self.mf, self.ctx, OFF_LIG);
        let outra = self.b.ins().icmp_imm_s(IntCC::NotEqual, cl, lig_ptr);
        self.sair_se(outra, k, &antes);
        let gp = self.i(g_ptr);
        let buf = self.b.ins().load(I64, MemFlagsData::new(), gp, off_buf);
        let tag = self.b.ins().load(I64, MemFlagsData::new(), buf, 16 * slot as i32);
        let definida = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, et::TRIVIAL);
        self.sair_se(definida, k, &antes);
        let t = self.i(w[0] as i64);
        let p = self.i(w[1] as i64);
        self.intrinsecas.insert(p, Intrinseca::Raiz);
        self.pilha.push(Ent::Val { tag: t, pay: p, dono: false, local: NENHUM });
        Some(())
    }

    /// `raiz(x)` com a instrução do processador: decimal não negativo, ou inteiro de 0 a 2^53
    /// (o mesmo resultado da função interna); o resto sai para o interpretador.
    fn raiz(&mut self, k: usize, fd: usize) -> R<bool> {
        let antes = self.pilha.clone();
        let arg = self.pilha[fd + 1];
        let x = match arg {
            Ent::Dec(v) => v,
            Ent::Int(v) => {
                let fora = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, v, EXATO);
                self.sair_se(fora, k, &antes);
                self.b.ins().fcvt_from_sint(F64, v)
            }
            Ent::Val { tag, pay, .. } => {
                let fim = self.b.create_block();
                self.b.append_block_param(fim, F64);
                let bi = self.b.create_block();
                let bd = self.b.create_block();
                let sai = self.b.create_block();
                let eh_dec = self.b.ins().icmp_imm_s(IntCC::Equal, tag, et::DEC);
                self.b.ins().brif(eh_dec, bd, &[], bi, &[]);
                self.b.switch_to_block(bd);
                let xd = self.b.ins().bitcast(F64, MemFlagsData::new(), pay);
                self.b.ins().jump(fim, &[BlockArg::Value(xd)]);
                self.b.switch_to_block(bi);
                let eh_int = self.b.ins().icmp_imm_s(IntCC::Equal, tag, et::INT);
                let pequeno = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, pay, EXATO);
                let ok = self.b.ins().band(eh_int, pequeno);
                let bconv = self.b.create_block();
                self.b.ins().brif(ok, bconv, &[], sai, &[]);
                self.b.switch_to_block(bconv);
                let xi = self.b.ins().fcvt_from_sint(F64, pay);
                self.b.ins().jump(fim, &[BlockArg::Value(xi)]);
                self.b.switch_to_block(sai);
                self.sair(&antes, Some(k), SAIU, 2 * k);
                self.b.switch_to_block(fim);
                self.b.block_params(fim)[0]
            }
            _ => {
                self.sair(&antes, Some(k), SAIU, 2 * k);
                let morto = self.b.create_block();
                self.b.switch_to_block(morto);
                self.b.ins().f64const(0.0)
            }
        };
        let z = self.b.ins().f64const(0.0);
        let neg = self.b.ins().fcmp(FloatCC::LessThan, x, z);
        self.sair_se(neg, k, &antes);
        let r = self.b.ins().sqrt(x);
        self.pilha.truncate(fd);
        self.soltar(arg);
        self.pilha.push(Ent::Dec(r));
        if self.an.raiz_chamada[k] {
            // o bloco continua (a instrução seguinte não é entrada)
            return Ok(false);
        }
        self.ir_para(k + 1)?;
        Ok(true)
    }

    /// Resultado de uma leitura perfilada (instrução `k`). Camada 1: anota o tipo visto. Camada 2,
    /// com um tipo suposto: confere e devolve o valor já com o tipo (solto em registrador); se não
    /// for o tipo, anota, conta a falha e sai para o interpretador logo depois da instrução.
    fn perfilar(&mut self, k: usize, e: Ent) -> Ent {
        let mf = MemFlagsData::new();
        let (tag, pay) = match e {
            Ent::Val { tag, pay, .. } => (tag, pay),
            outro => {
                // tipo já conhecido (função embutida...): a camada 1 anota o bit fixo
                if self.camada == 1 {
                    let bit = match outro {
                        Ent::Int(_) => 4,
                        Ent::Dec(_) => 8,
                        Ent::Bool(_) => 2,
                        Ent::Nulo => 1,
                        _ => 16,
                    };
                    let end = self.i(self.end_tipos + k as i64);
                    let velho = self.b.ins().load(I8, mf, end, 0);
                    let novo = self.b.ins().bor_imm_s(velho, bit);
                    self.b.ins().store(mf, novo, end, 0);
                }
                return outro;
            }
        };
        if self.camada == 1 {
            let quatro = self.i(4);
            let pos = self.b.ins().umin(tag, quatro);
            let um = self.i(1);
            let bit = self.b.ins().ishl(um, pos);
            let bit8 = self.b.ins().ireduce(I8, bit);
            let end = self.i(self.end_tipos + k as i64);
            let velho = self.b.ins().load(I8, mf, end, 0);
            let novo = self.b.ins().bor(velho, bit8);
            self.b.ins().store(mf, novo, end, 0);
            return e;
        }
        let esperado = match self.an.especulado[k] {
            T::Int => et::INT,
            T::Dec => et::DEC,
            T::Bool => et::BOOL,
            T::Nulo => et::NULO,
            _ => return e,
        };
        let difere = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, esperado);
        let falha = self.b.create_block();
        let ok = self.b.create_block();
        self.b.ins().brif(difere, falha, &[], ok, &[]);
        self.b.switch_to_block(falha);
        {
            let quatro = self.i(4);
            let pos = self.b.ins().umin(tag, quatro);
            let um = self.i(1);
            let bit = self.b.ins().ishl(um, pos);
            let bit8 = self.b.ins().ireduce(I8, bit);
            let end = self.i(self.end_tipos + k as i64);
            let velho = self.b.ins().load(I8, mf, end, 0);
            let novo = self.b.ins().bor(velho, bit8);
            self.b.ins().store(mf, novo, end, 0);
            let pf = self.i(self.perfil);
            let f = self.b.ins().load(I64, mf, pf, super::PERFIL_FALHAS);
            let f1 = self.b.ins().iadd_imm_s(f, 1);
            self.b.ins().store(mf, f1, pf, super::PERFIL_FALHAS);
            let muitas = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, f1, super::MAX_FALHAS);
            let um = self.i(1);
            let zero = self.i(0);
            let rec = self.b.ins().select(muitas, um, zero);
            let velho_rec = self.b.ins().load(I64, mf, pf, super::PERFIL_RECOMPILAR);
            let rec2 = self.b.ins().bor(velho_rec, rec);
            self.b.ins().store(mf, rec2, pf, super::PERFIL_RECOMPILAR);
            if let Some((r, p)) = self.regiao.clone() {
                self.soltar(e);
                self.sair(&p, Some(r), SAIU, 2 * r);
            } else {
                let mut p = self.pilha.clone();
                p.push(e);
                self.sair(&p, Some(k + 1), SAIU, 2 * (k + 1));
            }
        }
        self.b.switch_to_block(ok);
        match esperado {
            et::INT => Ent::Int(pay),
            et::DEC => Ent::Dec(self.b.ins().bitcast(F64, MemFlagsData::new(), pay)),
            et::BOOL => Ent::Bool(self.b.ins().ireduce(I8, pay)),
            _ => Ent::Nulo,
        }
    }

    /// Na camada 2, o caminho lento da instrução `k` (que não deveria acontecer) vira uma saída
    /// para o interpretador: sem chamadas a funções de apoio dentro do laço, os valores ficam em
    /// registradores. A saída anota o bit 5 no perfil (a próxima compilação usa a função de
    /// apoio ali) e conta como falha de suposição. Devolve se gerou a saída.
    fn lento_vira_saida(&mut self, k: usize, antes: &[Ent]) -> bool {
        let mf = MemFlagsData::new();
        if self.camada < 2 {
            // camada 1: anota que o caminho lento foi usado aqui (a camada 2 o mantém)
            let end = self.i(self.end_tipos + k as i64);
            let velho = self.b.ins().load(I8, mf, end, 0);
            let novo = self.b.ins().bor_imm_s(velho, 32);
            self.b.ins().store(mf, novo, end, 0);
            return false;
        }
        if self.an.lento_visto(k) {
            return false;
        }
        let end = self.i(self.end_tipos + k as i64);
        let velho = self.b.ins().load(I8, mf, end, 0);
        let novo = self.b.ins().bor_imm_s(velho, 32);
        self.b.ins().store(mf, novo, end, 0);
        let pf = self.i(self.perfil);
        let f = self.b.ins().load(I64, mf, pf, super::PERFIL_FALHAS);
        let f1 = self.b.ins().iadd_imm_s(f, 1);
        self.b.ins().store(mf, f1, pf, super::PERFIL_FALHAS);
        let muitas = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, f1, super::MAX_FALHAS);
        let um = self.i(1);
        let zero = self.i(0);
        let rec = self.b.ins().select(muitas, um, zero);
        let vr = self.b.ins().load(I64, mf, pf, super::PERFIL_RECOMPILAR);
        let rec2 = self.b.ins().bor(vr, rec);
        self.b.ins().store(mf, rec2, pf, super::PERFIL_RECOMPILAR);
        self.sair(antes, Some(k), SAIU, 2 * k);
        true
    }

    /// Camada 1: conta uma volta de laço (ou entrada) e, no limite, pede a recompilação. Devolve
    /// o I8 "chegou no limite".
    fn contar_volta(&mut self) -> Value {
        let mf = MemFlagsData::new();
        let pf = self.i(self.perfil);
        let v = self.b.ins().load(I64, mf, pf, super::PERFIL_VOLTAS);
        let v1 = self.b.ins().iadd_imm_s(v, 1);
        self.b.ins().store(mf, v1, pf, super::PERFIL_VOLTAS);
        let lim = self.b.ins().icmp_imm_s(IntCC::Equal, v1, super::limite_camada2());
        let um = self.i(1);
        let zero = self.i(0);
        let rec = self.b.ins().select(lim, um, zero);
        let velho = self.b.ins().load(I64, mf, pf, super::PERFIL_RECOMPILAR);
        let novo = self.b.ins().bor(velho, rec);
        self.b.ins().store(mf, novo, pf, super::PERFIL_RECOMPILAR);
        lim
    }

    /// Endereço do `Vetor` de itens de uma lista (`l`: o valor dentro do bloco do Rc), próprio ou
    /// compartilhado com um `para cada`: o tipo do vetor (0 geral, 1 inteiros, 2 decimais, 3
    /// booleanos) no começo e o `Vec` 8 bytes depois. O `Itens` próprio já tem esse layout; o
    /// compartilhado (tipo 4) aponta para um `Vetor` num `Rc`.
    fn vetor_da_lista(&mut self, lo: &super::LayoutObjetos, l: Value) -> Value {
        let mf = MemFlagsData::new();
        let it = self.b.ins().iadd_imm_s(l, lo.lista_itens as i64);
        let itag = self.b.ins().load(I64, mf, it, 0);
        let rc = self.b.ins().load(I64, mf, it, 8);
        let comp = self.b.ins().iadd_imm_s(rc, super::OFF_RC_VALOR as i64);
        let eh_comp = self.b.ins().icmp_imm_s(IntCC::Equal, itag, 4);
        self.b.ins().select(eh_comp, comp, it)
    }

    /// Variável local de onde veio a lista (emprestada), para guardar a conferência.
    fn local_da_lista(&self, obj: Ent) -> Option<usize> {
        match obj {
            Ent::Val { dono: false, local, .. } if (local as usize) < self.nl => Some(local as usize),
            _ => None,
        }
    }

    /// Lista compacta conferida: (endereço, tamanho) do `Vec`. Na primeira vez no trecho, confere
    /// (senão vai para `lento`): lista, índice inteiro, sem empréstimo, própria (não compartilhada
    /// com um `para cada`) e do tipo `tipo`, o que vale para ler e gravar; depois, usa o que
    /// guardou para a variável `l`.
    #[allow(clippy::too_many_arguments)]
    fn lista_compacta(&mut self, l: Option<usize>, tipo: i64, gravar: bool, to: Value, po: Value, ti: Value, lento: Block, lo: &super::LayoutObjetos) -> (Value, Value) {
        if let Some(Some((t, p, n, g))) = l.map(|l| self.listas[l]) {
            if t == tipo && (g || !gravar) {
                let ei = self.b.ins().icmp_imm_s(IntCC::Equal, ti, et::INT);
                self.exigir(ei, lento);
                return (p, n);
            }
        }
        let mf = MemFlagsData::new();
        let el = self.b.ins().icmp_imm_s(IntCC::Equal, to, et::LISTA);
        let ei = self.b.ins().icmp_imm_s(IntCC::Equal, ti, et::INT);
        let ok = self.b.ins().band(el, ei);
        self.exigir(ok, lento);
        let _ = gravar;
        let lp = self.b.ins().iadd_imm_s(po, super::OFF_RC_VALOR as i64);
        let flag = self.b.ins().load(I64, mf, lp, lo.lista_flag);
        let livre = self.b.ins().icmp_imm_s(IntCC::Equal, flag, 0);
        self.exigir(livre, lento);
        // o tipo do Itens: 0 a 3 é o próprio vetor (o compartilhado, 4, não é `tipo`)
        let it = self.b.ins().iadd_imm_s(lp, lo.lista_itens as i64);
        let vtag = self.b.ins().load(I64, mf, it, 0);
        let eh = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, tipo);
        self.exigir(eh, lento);
        let ptr = self.b.ins().load(I64, mf, it, 8 + lo.vec.ptr);
        let len = self.b.ins().load(I64, mf, it, 8 + lo.vec.len);
        if let Some(l) = l {
            self.listas[l] = Some((tipo, ptr, len, true));
        }
        (ptr, len)
    }

    /// INDEX na camada 2 quando só listas compactas do tipo suposto passaram por aqui: qualquer
    /// outra coisa sai para o interpretador (e conta como falha); o item vem solto.
    #[allow(clippy::too_many_arguments)]
    fn indice_compacto(&mut self, k: usize, antes: &[Ent], obj: Ent, i: Ent, (to, po, pi): (Value, Value, Value), tipo: i64, ty: Type, desl: i64, lo: &super::LayoutObjetos) -> R<()> {
        let lento = self.b.create_block();
        self.b.set_cold_block(lento);
        let (_, ti0) = (0, self.par(i).0);
        let l = self.local_da_lista(obj);
        let (ptr, len) = self.lista_compacta(l, tipo, false, to, po, ti0, lento, lo);
        let i1 = self.b.ins().iadd_imm_s(pi, -1);
        let dentro = self.b.ins().icmp(IntCC::UnsignedLessThan, i1, len);
        self.exigir(dentro, lento);
        let d = self.b.ins().ishl_imm_s(i1, desl);
        let e = self.b.ins().iadd(ptr, d);
        let v = self.b.ins().load(ty, MemFlagsData::new(), e, 0);
        self.soltar(obj);
        self.soltar(i);
        let r = match tipo {
            1 => Ent::Int(v),
            2 => Ent::Dec(v),
            _ => Ent::Bool(v),
        };
        // (o bloco atual termina antes de gerar a saída)
        let segue = self.b.create_block();
        self.b.ins().jump(segue, &[]);
        self.b.switch_to_block(lento);
        if !self.lento_vira_saida(k, antes) {
            return Err(Recusa);
        }
        self.b.switch_to_block(segue);
        self.pilha.push(r);
        Ok(())
    }

    /// Item `i1` de uma lista compacta (`vtag` 1, 2 ou 3) como o par (tipo, conteúdo) de um
    /// `Valor`, entregue a `fim`.
    fn item_compacto(&mut self, vtag: Value, ptr: Value, i1: Value, fim: Block) {
        let mf = MemFlagsData::new();
        let eh_bool = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, 3);
        let bb = self.b.create_block();
        let b8 = self.b.create_block();
        self.b.ins().brif(eh_bool, bb, &[], b8, &[]);
        self.b.switch_to_block(b8);
        let d = self.b.ins().ishl_imm_s(i1, 3);
        let e = self.b.ins().iadd(ptr, d);
        let v = self.b.ins().load(I64, mf, e, 0);
        let eh_int = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, 1);
        let ti = self.i(et::INT);
        let td = self.i(et::DEC);
        let t = self.b.ins().select(eh_int, ti, td);
        self.b.ins().jump(fim, &[BlockArg::Value(t), BlockArg::Value(v)]);
        self.b.switch_to_block(bb);
        let e = self.b.ins().iadd(ptr, i1);
        let v = self.b.ins().uload8(I64, mf, e, 0);
        let tb = self.i(et::BOOL);
        self.b.ins().jump(fim, &[BlockArg::Value(tb), BlockArg::Value(v)]);
    }

    /// Segue para um bloco novo se `ok`, senão para `lento`.
    fn exigir(&mut self, ok: Value, lento: Block) {
        let b = self.b.create_block();
        self.b.ins().brif(ok, b, &[], lento, &[]);
        self.b.switch_to_block(b);
    }

    /// Mais uma referência a um item lido (os triviais não contam; um iterador vai para `lento`).
    fn copiar_item(&mut self, t: Value, p: Value, fim: Block, lento: Block) {
        let heap = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, t, et::TRIVIAL);
        let b4 = self.b.create_block();
        self.b.ins().brif(heap, b4, &[], fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
        self.b.switch_to_block(b4);
        let nao_iter = self.b.ins().icmp_imm_s(IntCC::NotEqual, t, et::ITER);
        self.exigir(nao_iter, lento);
        let mf = MemFlagsData::new();
        let forte = self.b.ins().load(I64, mf, p, 0);
        let forte1 = self.b.ins().iadd_imm_s(forte, 1);
        self.b.ins().store(mf, forte1, p, 0);
        self.b.ins().jump(fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
    }

    /// INDEX: `lista[inteiro]` dentro dos limites lido direto; o resto pela função de apoio.
    fn indice(&mut self, k: usize) -> R<()> {
        let antes = self.pilha.clone();
        let i = self.pop()?;
        let obj = self.pop()?;
        let (to, po) = self.par(obj);
        let (ti, pi) = self.par(i);
        let fim = self.b.create_block();
        self.b.append_block_param(fim, I64);
        self.b.append_block_param(fim, I64);
        let lento = self.b.create_block();
        // camada 2 com listas compactas vistas e o tipo do item suposto: lê o número solto
        // (tipo do vetor, tipo do valor, deslocamento do índice)
        let listas = self.an.listas[k];
        let compacto = if self.camada >= 2 && listas & 1 != 0 {
            match self.an.especulado[k] {
                T::Int => Some((1i64, I64, 3i64)),
                T::Dec => Some((2, F64, 3)),
                T::Bool => Some((3, I8, 0)),
                _ => None,
            }
        } else {
            None
        };
        if let Some((tipo, ty, desl)) = compacto {
            if listas == 1 && !self.an.lento_visto(k) {
                if let Some(lo) = super::layout_objetos() {
                    return self.indice_compacto(k, &antes, obj, i, (to, po, pi), tipo, ty, desl, &lo);
                }
            }
        }
        let fim_c = compacto.map(|(_, ty, _)| {
            let b = self.b.create_block();
            self.b.append_block_param(b, ty);
            b
        });
        match super::layout_objetos() {
            Some(lo) => {
                let mf = MemFlagsData::new();
                let el = self.b.ins().icmp_imm_s(IntCC::Equal, to, et::LISTA);
                let ei = self.b.ins().icmp_imm_s(IntCC::Equal, ti, et::INT);
                let ok = self.b.ins().band(el, ei);
                self.exigir(ok, lento);
                let l = self.b.ins().iadd_imm_s(po, super::OFF_RC_VALOR as i64);
                let flag = self.b.ins().load(I64, mf, l, lo.lista_flag);
                let livre = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, flag, 0);
                self.exigir(livre, lento);
                let vp = self.vetor_da_lista(&lo, l);
                let vtag = self.b.ins().load(I64, mf, vp, 0);
                let ptr = self.b.ins().load(I64, mf, vp, 8 + lo.vec.ptr);
                let len = self.b.ins().load(I64, mf, vp, 8 + lo.vec.len);
                let i1 = self.b.ins().iadd_imm_s(pi, -1);
                let dentro = self.b.ins().icmp(IntCC::UnsignedLessThan, i1, len);
                self.exigir(dentro, lento);
                if let (Some((tipo, ty, desl)), Some(fc)) = (compacto, fim_c) {
                    let eh = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, tipo);
                    let bc = self.b.create_block();
                    let bo = self.b.create_block();
                    self.b.ins().brif(eh, bc, &[], bo, &[]);
                    self.b.switch_to_block(bc);
                    let d = self.b.ins().ishl_imm_s(i1, desl);
                    let e = self.b.ins().iadd(ptr, d);
                    let v = self.b.ins().load(ty, mf, e, 0);
                    self.soltar(obj);
                    self.soltar(i);
                    self.b.ins().jump(fc, &[BlockArg::Value(v)]);
                    self.b.switch_to_block(bo);
                }
                if compacto.is_none() || listas & 2 != 0 {
                    // sem suposição: as compactas viram o par (tipo, conteúdo) do item
                    if compacto.is_none() && listas != 2 {
                        let geral = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, 0);
                        let bg = self.b.create_block();
                        let bc = self.b.create_block();
                        self.b.ins().brif(geral, bg, &[], bc, &[]);
                        self.b.switch_to_block(bc);
                        self.item_compacto(vtag, ptr, i1, fim);
                        self.b.switch_to_block(bg);
                    } else {
                        let geral = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, 0);
                        self.exigir(geral, lento);
                    }
                    let desl = self.b.ins().imul_imm_s(i1, 16);
                    let e = self.b.ins().iadd(ptr, desl);
                    let t = self.b.ins().load(I64, mf, e, 0);
                    let p = self.b.ins().load(I64, mf, e, 8);
                    self.copiar_item(t, p, fim, lento);
                } else {
                    self.b.ins().jump(lento, &[]);
                }
            }
            None => {
                self.b.ins().jump(lento, &[]);
            }
        }
        // resultado com o tipo suposto: o caminho geral entrega o valor conferido pelo perfilar
        let juntar = |g: &mut Self, e: Ent| -> R<()> {
            match (fim_c, e) {
                (Some(fc), Ent::Int(v)) | (Some(fc), Ent::Dec(v)) | (Some(fc), Ent::Bool(v)) => {
                    g.b.ins().jump(fc, &[BlockArg::Value(v)]);
                    g.b.switch_to_block(fc);
                    let v = g.b.block_params(fc)[0];
                    let r = match compacto {
                        Some((1, ..)) => Ent::Int(v),
                        Some((2, ..)) => Ent::Dec(v),
                        _ => Ent::Bool(v),
                    };
                    g.pilha.push(r);
                    Ok(())
                }
                (Some(_), _) => Err(Recusa),
                (None, e) => {
                    g.pilha.push(e);
                    Ok(())
                }
            }
        };
        self.b.switch_to_block(lento);
        if self.lento_vira_saida(k, &antes) {
            self.b.switch_to_block(fim);
            let tag = self.b.block_params(fim)[0];
            let pay = self.b.block_params(fim)[1];
            self.soltar(obj);
            self.soltar(i);
            let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
            return juntar(self, e);
        }
        let st = self.chamar(h::galo_jit_indice as usize, &[self.ctx, to, po, ti, pi]);
        self.recarregar();
        let err = self.b.create_block();
        let ok = self.b.create_block();
        self.b.ins().brif(st, err, &[], ok, &[]);
        self.b.switch_to_block(err);
        self.soltar(obj);
        self.soltar(i);
        let p = self.pilha.clone();
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&p, vivos, k);
        self.b.switch_to_block(ok);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let p = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
        self.b.switch_to_block(fim);
        let tag = self.b.block_params(fim)[0];
        let pay = self.b.block_params(fim)[1];
        self.soltar(obj);
        self.soltar(i);
        let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
        juntar(self, e)
    }

    /// STORE_INDEX: `lista[inteiro] = valor` direto quando a lista não está emprestada nem
    /// compartilhada e o valor não precisa entrar no coletor; o resto pela função de apoio.
    fn por_indice(&mut self, k: usize) -> R<()> {
        let antes = self.pilha.clone();
        let v = self.pop()?;
        let i = self.pop()?;
        let obj = self.pop()?;
        let v = self.possuir(v);
        let (tv, pv) = self.par(v);
        let (to, po) = self.par(obj);
        let (ti, pi) = self.par(i);
        // camada 2 com listas compactas vistas e um número de tipo conhecido: grava solto
        let listas = self.an.listas[k];
        let compacto = if self.camada >= 2 && listas & 1 != 0 {
            match v {
                Ent::Int(x) => Some((1i64, x, 3i64, false)),
                Ent::Dec(x) => Some((2, x, 3, false)),
                Ent::Bool(x) => Some((3, x, 0, true)),
                _ => None,
            }
        } else {
            None
        };
        if let Some((tipo, x, desl, byte)) = compacto {
            if listas == 1 && !self.an.lento_visto(k) {
                if let Some(lo) = super::layout_objetos() {
                    // só listas compactas desse tipo: o resto sai para o interpretador
                    let lento = self.b.create_block();
                    self.b.set_cold_block(lento);
                    let l = self.local_da_lista(obj);
                    let (ptr, len) = self.lista_compacta(l, tipo, true, to, po, ti, lento, &lo);
                    let i1 = self.b.ins().iadd_imm_s(pi, -1);
                    let dentro = self.b.ins().icmp(IntCC::UnsignedLessThan, i1, len);
                    self.exigir(dentro, lento);
                    let d = self.b.ins().ishl_imm_s(i1, desl);
                    let e = self.b.ins().iadd(ptr, d);
                    if byte {
                        self.b.ins().istore8(MemFlagsData::new(), x, e, 0);
                    } else {
                        self.b.ins().store(MemFlagsData::new(), x, e, 0);
                    }
                    self.soltar(obj);
                    self.soltar(i);
                    let segue = self.b.create_block();
                    self.b.ins().jump(segue, &[]);
                    self.b.switch_to_block(lento);
                    if !self.lento_vira_saida(k, &antes) {
                        return Err(Recusa);
                    }
                    self.b.switch_to_block(segue);
                    return Ok(());
                }
            }
        }
        let fim = self.b.create_block();
        let lento = self.b.create_block();
        match super::layout_objetos() {
            Some(lo) => {
                let mf = MemFlagsData::new();
                let el = self.b.ins().icmp_imm_s(IntCC::Equal, to, et::LISTA);
                let ei = self.b.ins().icmp_imm_s(IntCC::Equal, ti, et::INT);
                let ok = self.b.ins().band(el, ei);
                self.exigir(ok, lento);
                let l = self.b.ins().iadd_imm_s(po, super::OFF_RC_VALOR as i64);
                let flag = self.b.ins().load(I64, mf, l, lo.lista_flag);
                let livre = self.b.ins().icmp_imm_s(IntCC::Equal, flag, 0);
                self.exigir(livre, lento);
                let it = self.b.ins().iadd_imm_s(l, lo.lista_itens as i64);
                // próprio (tipo 0 a 3; o compartilhado, 4, precisa da cópia: função de apoio)
                let vtag = self.b.ins().load(I64, mf, it, 0);
                let proprio = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, vtag, 4);
                self.exigir(proprio, lento);
                let ptr = self.b.ins().load(I64, mf, it, 8 + lo.vec.ptr);
                let len = self.b.ins().load(I64, mf, it, 8 + lo.vec.len);
                let i1 = self.b.ins().iadd_imm_s(pi, -1);
                let dentro = self.b.ins().icmp(IntCC::UnsignedLessThan, i1, len);
                self.exigir(dentro, lento);
                if let Some((tipo, x, desl, byte)) = compacto {
                    let eh = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, tipo);
                    let bc = self.b.create_block();
                    let bo = self.b.create_block();
                    self.b.ins().brif(eh, bc, &[], bo, &[]);
                    self.b.switch_to_block(bc);
                    let d = self.b.ins().ishl_imm_s(i1, desl);
                    let e = self.b.ins().iadd(ptr, d);
                    if byte {
                        self.b.ins().istore8(mf, x, e, 0);
                    } else {
                        self.b.ins().store(mf, x, e, 0);
                    }
                    self.b.ins().jump(fim, &[]);
                    self.b.switch_to_block(bo);
                }
                // lista geral (só listas compactas vistas: vai para `lento`)
                let geral = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, 0);
                if compacto.is_none() && listas != 2 {
                    // sem suposição: numa compacta, grava se o valor for do tipo dela
                    let bg = self.b.create_block();
                    let bc = self.b.create_block();
                    self.b.ins().brif(geral, bg, &[], bc, &[]);
                    self.b.switch_to_block(bc);
                    let eh_bool = self.b.ins().icmp_imm_s(IntCC::Equal, vtag, 3);
                    let vt1 = self.b.ins().iadd_imm_s(vtag, 1);
                    let um = self.i(et::BOOL);
                    let esperado = self.b.ins().select(eh_bool, um, vt1);
                    let mesmo = self.b.ins().icmp(IntCC::Equal, tv, esperado);
                    self.exigir(mesmo, lento);
                    let bb = self.b.create_block();
                    let b8 = self.b.create_block();
                    self.b.ins().brif(eh_bool, bb, &[], b8, &[]);
                    self.b.switch_to_block(b8);
                    let d = self.b.ins().ishl_imm_s(i1, 3);
                    let e = self.b.ins().iadd(ptr, d);
                    self.b.ins().store(mf, pv, e, 0);
                    self.b.ins().jump(fim, &[]);
                    self.b.switch_to_block(bb);
                    let e = self.b.ins().iadd(ptr, i1);
                    self.b.ins().istore8(mf, pv, e, 0);
                    self.b.ins().jump(fim, &[]);
                    self.b.switch_to_block(bg);
                } else {
                    let geral = if compacto.is_some() && listas & 2 == 0 { self.b.ins().iconst(I8, 0) } else { geral };
                    self.exigir(geral, lento);
                }
                // um contêiner numa lista fora do coletor: a função de apoio a registra
                let gc = self.b.ins().load(I32, mf, l, lo.lista_gc);
                let fora = self.b.ins().icmp_imm_s(IntCC::Equal, gc, 0);
                let mascara = self.i(CONTEINERES);
                let bit = self.b.ins().ushr(mascara, tv);
                let bit1 = self.b.ins().band_imm_s(bit, 1);
                let cont = self.b.ins().icmp_imm_s(IntCC::NotEqual, bit1, 0);
                let precisa = self.b.ins().band(fora, cont);
                let nao = self.b.ins().icmp_imm_s(IntCC::Equal, precisa, 0);
                self.exigir(nao, lento);
                let desl = self.b.ins().imul_imm_s(i1, 16);
                let e = self.b.ins().iadd(ptr, desl);
                let ot = self.b.ins().load(I64, mf, e, 0);
                let op_ = self.b.ins().load(I64, mf, e, 8);
                self.b.ins().store(mf, tv, e, 0);
                self.b.ins().store(mf, pv, e, 8);
                self.soltar_par(ot, op_);
                self.b.ins().jump(fim, &[]);
            }
            None => {
                self.b.ins().jump(lento, &[]);
            }
        }
        self.b.switch_to_block(lento);
        // (o valor já tem dono: a saída o devolve à pilha com dono)
        let mut antes2 = antes.clone();
        if let Some(ult) = antes2.last_mut() {
            *ult = v;
        }
        if self.lento_vira_saida(k, &antes2) {
            self.b.switch_to_block(fim);
            self.soltar(obj);
            self.soltar(i);
            return Ok(());
        }
        self.b.ins().store(self.mf, tv, self.ctx, OFF_ARG);
        self.b.ins().store(self.mf, pv, self.ctx, OFF_ARG + 8);
        let st = self.chamar(h::galo_jit_por_indice as usize, &[self.ctx, to, po, ti, pi]);
        self.recarregar();
        let err = self.b.create_block();
        self.b.ins().brif(st, err, &[], fim, &[]);
        self.b.switch_to_block(err);
        self.soltar(obj);
        self.soltar(i);
        let p = self.pilha.clone();
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&p, vivos, k);
        self.b.switch_to_block(fim);
        self.soltar(obj);
        self.soltar(i);
        Ok(())
    }

    /// Campo do registro conhecido pelo cache da instrução `k` (o tipo visto pelo interpretador):
    /// confere o tipo na execução e devolve o endereço do vetor de valores (vai para `lento` se não
    /// for esse tipo, ou se o vetor estiver emprestado: `gravar` exige ninguém lendo).
    fn registro_do_cache(&mut self, k: usize, to: Value, po: Value, lento: Block, gravar: bool) -> Option<(Value, usize)> {
        let lo = super::layout_objetos()?;
        let (id, i) = self.co.cache_campo(k).get();
        if id == 0 || i & crate::vm::CACHE_METODO != 0 {
            return None;
        }
        let mf = MemFlagsData::new();
        let er = self.b.ins().icmp_imm_s(IntCC::Equal, to, et::REGISTRO);
        self.exigir(er, lento);
        let r = self.b.ins().iadd_imm_s(po, super::OFF_RC_VALOR as i64);
        let tipo_rc = self.b.ins().load(I64, mf, r, lo.reg_tipo);
        let off_id = super::OFF_RC_VALOR + std::mem::offset_of!(crate::valores::TipoRegistro, id) as i32;
        let tid = self.b.ins().load(I64, mf, tipo_rc, off_id);
        let mesmo = self.b.ins().icmp_imm_s(IntCC::Equal, tid, id as i64);
        self.exigir(mesmo, lento);
        if gravar {
            let off_t = super::OFF_RC_VALOR + std::mem::offset_of!(crate::valores::TipoRegistro, tem_tipos) as i32;
            let tt = self.b.ins().load(I64, mf, tipo_rc, off_t);
            let sem = self.b.ins().icmp_imm_s(IntCC::Equal, tt, 0);
            self.exigir(sem, lento);
        }
        let flag = self.b.ins().load(I64, mf, r, lo.reg_flag);
        let livre = if gravar {
            self.b.ins().icmp_imm_s(IntCC::Equal, flag, 0)
        } else {
            self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, flag, 0)
        };
        self.exigir(livre, lento);
        let len = self.b.ins().load(I64, mf, r, lo.reg_vec + lo.vec.len);
        let dentro = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, len, i as i64);
        self.exigir(dentro, lento);
        let ptr = self.b.ins().load(I64, mf, r, lo.reg_vec + lo.vec.ptr);
        Some((ptr, i as usize))
    }

    /// Registro guardado na variável local `l` e conferido (tipo `id` do cache da instrução `k`):
    /// devolve o endereço dos valores. A primeira conferência no trecho sai para o interpretador
    /// se o registro não for desse tipo (ou estiver emprestado para escrita); as seguintes usam o
    /// endereço já conferido.
    fn registro_conferido(&mut self, k: usize, l: usize, obj: Ent, id: u64, i: u32) -> Option<Value> {
        if let Some((rid, p, _)) = self.registros[l] {
            if rid == id {
                return Some(p);
            }
        }
        let lo = super::layout_objetos()?;
        let antes = self.pilha.clone();
        let (to, po) = match obj {
            Ent::Val { tag, pay, .. } => (tag, pay),
            _ => return None,
        };
        let mf = MemFlagsData::new();
        let nao = self.b.ins().icmp_imm_s(IntCC::NotEqual, to, et::REGISTRO);
        self.sair_se(nao, k, &antes);
        let r = self.b.ins().iadd_imm_s(po, super::OFF_RC_VALOR as i64);
        let tipo_rc = self.b.ins().load(I64, mf, r, lo.reg_tipo);
        let off_id = super::OFF_RC_VALOR + std::mem::offset_of!(crate::valores::TipoRegistro, id) as i32;
        let tid = self.b.ins().load(I64, mf, tipo_rc, off_id);
        let outro = self.b.ins().icmp_imm_s(IntCC::NotEqual, tid, id as i64);
        self.sair_se(outro, k, &antes);
        let flag = self.b.ins().load(I64, mf, r, lo.reg_flag);
        let escrito = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, flag, 0);
        self.sair_se(escrito, k, &antes);
        let len = self.b.ins().load(I64, mf, r, lo.reg_vec + lo.vec.len);
        let curto = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, len, i as i64);
        self.sair_se(curto, k, &antes);
        let ptr = self.b.ins().load(I64, mf, r, lo.reg_vec + lo.vec.ptr);
        self.registros[l] = Some((id, ptr, false));
        Some(ptr)
    }

    /// GET_FIELD de um registro numa variável local, com o tipo do cache da instrução.
    fn campo_de_local(&mut self, k: usize, l: usize) -> R<bool> {
        let (id, i) = self.co.cache_campo(k).get();
        if id == 0 || i & crate::vm::CACHE_METODO != 0 || super::layout_objetos().is_none() {
            return Ok(false);
        }
        let obj = *self.pilha.last().ok_or(Recusa)?;
        let antes = self.pilha.clone();
        let ptr = match self.registro_conferido(k, l, obj, id, i) {
            Some(p) => p,
            None => return Ok(false),
        };
        self.pilha.pop();
        let mf = MemFlagsData::new();
        let t = self.b.ins().load(I64, mf, ptr, 16 * i as i32);
        // tipo suposto (camada 2): confere a etiqueta e lê o valor solto, sem contagem
        if self.camada >= 2 {
            let (esperado, tipo) = match self.an.especulado[k] {
                T::Int => (et::INT, I64),
                T::Dec => (et::DEC, F64),
                T::Bool => (et::BOOL, I8),
                _ => (-1, I64),
            };
            if esperado >= 0 {
                let difere = self.b.ins().icmp_imm_s(IntCC::NotEqual, t, esperado);
                self.sair_se(difere, k, &antes);
                let v = self.b.ins().load(tipo, mf, ptr, 16 * i as i32 + 8);
                let e = match esperado {
                    et::INT => Ent::Int(v),
                    et::DEC => Ent::Dec(v),
                    _ => Ent::Bool(v),
                };
                self.pilha.push(e);
                return Ok(true);
            }
        }
        let p = self.b.ins().load(I64, mf, ptr, 16 * i as i32 + 8);
        // cópia: mais uma referência (um iterador num campo não acontece: sai)
        let fim = self.b.create_block();
        self.b.append_block_param(fim, I64);
        self.b.append_block_param(fim, I64);
        let heap = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, t, et::TRIVIAL);
        let binc = self.b.create_block();
        self.b.ins().brif(heap, binc, &[], fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
        self.b.switch_to_block(binc);
        let iter = self.b.ins().icmp_imm_s(IntCC::Equal, t, et::ITER);
        self.sair_se(iter, k, &antes);
        let forte = self.b.ins().load(I64, mf, p, 0);
        let forte1 = self.b.ins().iadd_imm_s(forte, 1);
        self.b.ins().store(mf, forte1, p, 0);
        self.b.ins().jump(fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
        self.b.switch_to_block(fim);
        let tag = self.b.block_params(fim)[0];
        let pay = self.b.block_params(fim)[1];
        let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
        self.pilha.push(e);
        Ok(true)
    }

    /// SET_FIELD num registro de variável local já conferido neste trecho.
    fn por_campo_de_local(&mut self, k: usize, l: usize) -> R<bool> {
        let (id, i) = self.co.cache_campo(k).get();
        if id == 0 || i & crate::vm::CACHE_METODO != 0 {
            return Ok(false);
        }
        let lo = match super::layout_objetos() {
            Some(lo) => lo,
            None => return Ok(false),
        };
        let (ptr, gravavel) = match self.registros[l] {
            Some((rid, p, g)) if rid == id => (p, g),
            _ => return Ok(false),
        };
        let antes = self.pilha.clone();
        let v = self.pop()?;
        let obj = self.pop()?;
        let po = match obj {
            Ent::Val { pay, .. } => pay,
            _ => return Err(Recusa),
        };
        let mf = MemFlagsData::new();
        if !gravavel {
            // campos com tipo anotado (conferir) ou registro emprestado: o interpretador grava
            let r = self.b.ins().iadd_imm_s(po, super::OFF_RC_VALOR as i64);
            let tipo_rc = self.b.ins().load(I64, mf, r, lo.reg_tipo);
            let off_t = super::OFF_RC_VALOR + std::mem::offset_of!(crate::valores::TipoRegistro, tem_tipos) as i32;
            let tt = self.b.ins().load(I64, mf, tipo_rc, off_t);
            self.sair_se(tt, k, &antes);
            let flag = self.b.ins().load(I64, mf, r, lo.reg_flag);
            self.sair_se(flag, k, &antes);
            self.registros[l] = Some((id, ptr, true));
        }
        let v = self.possuir(v);
        let (tv, pv) = self.par(v);
        let ot = self.b.ins().load(I64, mf, ptr, 16 * i as i32);
        let op_ = self.b.ins().load(I64, mf, ptr, 16 * i as i32 + 8);
        self.b.ins().store(mf, tv, ptr, 16 * i as i32);
        self.b.ins().store(mf, pv, ptr, 16 * i as i32 + 8);
        self.soltar_par(ot, op_);
        Ok(true)
    }

    /// GET_FIELD: campo de registro do tipo que o interpretador viu direto; o resto pela função
    /// de apoio.
    fn campo(&mut self, k: usize) -> R<()> {
        if let Some(&Ent::Val { dono: false, local, .. }) = self.pilha.last() {
            if local != NENHUM && self.campo_de_local(k, local as usize)? {
                return Ok(());
            }
        }
        let obj = self.pop()?;
        let (to, po) = self.par(obj);
        let fim = self.b.create_block();
        self.b.append_block_param(fim, I64);
        self.b.append_block_param(fim, I64);
        let lento = self.b.create_block();
        match self.registro_do_cache(k, to, po, lento, false) {
            Some((ptr, i)) => {
                let mf = MemFlagsData::new();
                let t = self.b.ins().load(I64, mf, ptr, 16 * i as i32);
                let p = self.b.ins().load(I64, mf, ptr, 16 * i as i32 + 8);
                self.copiar_item(t, p, fim, lento);
            }
            None => {
                self.b.ins().jump(lento, &[]);
            }
        }
        self.b.switch_to_block(lento);
        let ki = self.i(k as i64);
        let st = self.chamar(h::galo_jit_campo as usize, &[self.ctx, ki, to, po]);
        self.recarregar();
        let err = self.b.create_block();
        let ok = self.b.create_block();
        self.b.ins().brif(st, err, &[], ok, &[]);
        self.b.switch_to_block(err);
        self.soltar(obj);
        let p = self.pilha.clone();
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&p, vivos, k);
        self.b.switch_to_block(ok);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let p = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(fim, &[BlockArg::Value(t), BlockArg::Value(p)]);
        self.b.switch_to_block(fim);
        let tag = self.b.block_params(fim)[0];
        let pay = self.b.block_params(fim)[1];
        self.soltar(obj);
        let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
        self.pilha.push(e);
        Ok(())
    }

    /// SET_FIELD: campo sem tipo anotado de registro do tipo que o interpretador viu, gravado
    /// direto; o resto pela função de apoio.
    fn por_campo(&mut self, k: usize) -> R<()> {
        if self.pilha.len() >= 2 {
            if let Ent::Val { dono: false, local, .. } = self.pilha[self.pilha.len() - 2] {
                if local != NENHUM && self.por_campo_de_local(k, local as usize)? {
                    return Ok(());
                }
            }
        }
        let v = self.pop()?;
        let obj = self.pop()?;
        let v = self.possuir(v);
        let (tv, pv) = self.par(v);
        let (to, po) = self.par(obj);
        let fim = self.b.create_block();
        let lento = self.b.create_block();
        match self.registro_do_cache(k, to, po, lento, true) {
            Some((ptr, i)) => {
                let mf = MemFlagsData::new();
                let ot = self.b.ins().load(I64, mf, ptr, 16 * i as i32);
                let op_ = self.b.ins().load(I64, mf, ptr, 16 * i as i32 + 8);
                self.b.ins().store(mf, tv, ptr, 16 * i as i32);
                self.b.ins().store(mf, pv, ptr, 16 * i as i32 + 8);
                self.soltar_par(ot, op_);
                self.b.ins().jump(fim, &[]);
            }
            None => {
                self.b.ins().jump(lento, &[]);
            }
        }
        self.b.switch_to_block(lento);
        self.b.ins().store(self.mf, tv, self.ctx, OFF_ARG);
        self.b.ins().store(self.mf, pv, self.ctx, OFF_ARG + 8);
        let ki = self.i(k as i64);
        let st = self.chamar(h::galo_jit_por_campo as usize, &[self.ctx, ki, to, po]);
        self.recarregar();
        let err = self.b.create_block();
        self.b.ins().brif(st, err, &[], fim, &[]);
        self.b.switch_to_block(err);
        self.soltar(obj);
        let p = self.pilha.clone();
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&p, vivos, k);
        self.b.switch_to_block(fim);
        self.soltar(obj);
        Ok(())
    }

    fn store_local(&mut self, l: usize) -> R<()> {
        self.registros[l] = None;
        self.listas[l] = None;
        let e = self.pop()?;
        if let Ent::Val { dono: false, local, .. } = e {
            if local as usize == l {
                return Ok(()); // x = x
            }
        }
        // o que ainda está emprestado desta variável na pilha passa a ter dono
        for d in 0..self.pilha.len() {
            if let Ent::Val { dono: false, local, .. } = self.pilha[d] {
                if local as usize == l {
                    let e2 = self.possuir(self.pilha[d]);
                    self.pilha[d] = e2;
                }
            }
        }
        let antigo = self.tipos[l];
        // a memória pode ter o dono de um valor (que precisa ser liberado)?
        let memoria_dona = !antigo.registrador() && !self.triv[l];
        let off = self.off_local(l);
        match e {
            Ent::Int(_) | Ent::Dec(_) | Ent::Bool(_) | Ent::Nulo => {
                let t = match e {
                    Ent::Int(v) => {
                        self.b.def_var(self.li[l], v);
                        T::Int
                    }
                    Ent::Dec(v) => {
                        self.b.def_var(self.lf[l], v);
                        T::Dec
                    }
                    Ent::Bool(v) => {
                        self.b.def_var(self.lb[l], v);
                        T::Bool
                    }
                    _ => T::Nulo,
                };
                self.triv[l] = true;
                if memoria_dona {
                    // a memória tinha o dono de um valor: grava o novo e libera o antigo
                    let q = self.q();
                    let ot = self.b.ins().load(I64, self.mf, q, off);
                    let opy = self.b.ins().load(I64, self.mf, q, off + 8);
                    self.gravar_trivial(off, t, l);
                    self.soltar_par(ot, opy);
                } else if antigo == t {
                    // mesmo tipo: só o conteúdo muda
                    self.gravar_conteudo(off, t, l);
                } else {
                    self.gravar_trivial(off, t, l);
                }
                self.tipos[l] = t;
            }
            Ent::Val { .. } => {
                let e = self.possuir(e);
                let (tag, pay) = self.par(e);
                if memoria_dona {
                    let q = self.q();
                    let ot = self.b.ins().load(I64, self.mf, q, off);
                    let opy = self.b.ins().load(I64, self.mf, q, off + 8);
                    self.gravar_par(off, tag, pay);
                    self.soltar_par(ot, opy);
                } else {
                    self.gravar_par(off, tag, pay);
                }
                self.tipos[l] = T::Val;
                self.triv[l] = false;
            }
            Ent::Faixa(_) => return Err(Recusa),
        }
        Ok(())
    }

    /// Booleano (I8) de uma condição; outro tipo é erro G310 na instrução `k`.
    fn booleano(&mut self, e: Ent, k: usize, contexto: i64) -> R<Value> {
        match e {
            Ent::Bool(b) => Ok(b),
            Ent::Val { tag, pay, .. } => {
                let nao = self.b.ins().icmp_imm_s(IntCC::NotEqual, tag, et::BOOL);
                let err = self.b.create_block();
                let ok = self.b.create_block();
                self.b.ins().brif(nao, err, &[], ok, &[]);
                self.b.switch_to_block(err);
                let c = self.i(contexto);
                self.chamar(h::galo_jit_erro_booleano as usize, &[self.ctx, c, tag, pay]);
                self.soltar(e);
                let p = self.pilha.clone();
                let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
                self.sair_erro(&p, vivos, k);
                self.b.switch_to_block(ok);
                Ok(self.b.ins().ireduce(I8, pay))
            }
            outro => {
                // tipo conhecido e não booleano: sempre erro
                let (tag, pay) = self.par(outro);
                let c = self.i(contexto);
                self.chamar(h::galo_jit_erro_booleano as usize, &[self.ctx, c, tag, pay]);
                let p = self.pilha.clone();
                let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
                self.sair_erro(&p, vivos, k);
                // código inalcançável a seguir: um bloco novo para continuar gerando
                let morto = self.b.create_block();
                self.b.switch_to_block(morto);
                Ok(self.b.ins().iconst(I8, 0))
            }
        }
    }

    /// Converte para decimal um inteiro (até 2^53, senão sai) ou decimal conhecidos.
    fn decimal(&mut self, e: Ent, k: usize, antes: &[Ent]) -> R<Value> {
        match e {
            Ent::Dec(v) => Ok(v),
            Ent::Int(v) => {
                let m = self.b.ins().iabs(v);
                let fora = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, m, EXATO);
                self.sair_se(fora, k, antes);
                Ok(self.b.ins().fcvt_from_sint(F64, v))
            }
            _ => Err(Recusa),
        }
    }

    /// Sai para o interpretador se `r` não for finito.
    fn finito(&mut self, r: Value, k: usize, antes: &[Ent]) {
        // r - r é 0 para um número finito e NaN para infinito ou NaN; dentro de um trecho puro, a
        // soma dessas diferenças é conferida uma vez só no fim
        let z = self.b.ins().fsub(r, r);
        if self.regiao.is_some() {
            self.adiado_f = Some(match self.adiado_f {
                Some(a) => self.b.ins().fadd(a, z),
                None => z,
            });
            return;
        }
        let nao = self.b.ins().fcmp(FloatCC::Unordered, z, z);
        self.sair_se(nao, k, antes);
    }

    fn aritmetica(&mut self, k: usize, o: u32) -> R<()> {
        use op::*;
        let antes = self.pilha.clone();
        let b = self.pop()?;
        let a = self.pop()?;
        let ta = tipo_de(a);
        let tb = tipo_de(b);
        let t = tipo_binario(o, ta, tb);
        let r = match (t, a, b) {
            (T::Int, Ent::Int(x), Ent::Int(y)) => match o {
                ADD | SUB | MUL => {
                    let (r, of) = match o {
                        ADD => self.b.ins().sadd_overflow(x, y),
                        SUB => self.b.ins().ssub_overflow(x, y),
                        _ => self.b.ins().smul_overflow(x, y),
                    };
                    self.adiar(of, k, &antes);
                    Ent::Int(r)
                }
                IDIV | MOD => {
                    // divisor zero e MIN // -1 ficam com o interpretador
                    let zero = self.b.ins().icmp_imm_s(IntCC::Equal, y, 0);
                    self.sair_se(zero, k, &antes);
                    let menos1 = self.b.ins().icmp_imm_s(IntCC::Equal, y, -1);
                    let min = self.b.ins().icmp_imm_s(IntCC::Equal, x, i64::MIN);
                    let ruim = self.b.ins().band(menos1, min);
                    self.sair_se(ruim, k, &antes);
                    let q = self.b.ins().sdiv(x, y);
                    let rem = self.b.ins().srem(x, y);
                    // piso: se o resto não é zero e tem sinal diferente do divisor, ajusta
                    let rnz = self.b.ins().icmp_imm_s(IntCC::NotEqual, rem, 0);
                    let x2 = self.b.ins().bxor(rem, y);
                    let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, x2, 0);
                    let ajusta = self.b.ins().band(rnz, neg);
                    if o == IDIV {
                        let q1 = self.b.ins().iadd_imm_s(q, -1);
                        Ent::Int(self.b.ins().select(ajusta, q1, q))
                    } else {
                        let r1 = self.b.ins().iadd(rem, y);
                        Ent::Int(self.b.ins().select(ajusta, r1, rem))
                    }
                }
                _ => return Err(Recusa),
            },
            (T::Dec, a, b) => {
                let x = self.decimal(a, k, &antes)?;
                let y = self.decimal(b, k, &antes)?;
                let r = match o {
                    ADD => self.b.ins().fadd(x, y),
                    SUB => self.b.ins().fsub(x, y),
                    MUL => self.b.ins().fmul(x, y),
                    DIV => {
                        let z = self.b.ins().f64const(0.0);
                        let zero = self.b.ins().fcmp(FloatCC::Equal, y, z);
                        self.sair_se(zero, k, &antes);
                        self.b.ins().fdiv(x, y)
                    }
                    _ => return Err(Recusa),
                };
                self.finito(r, k, &antes);
                Ent::Dec(r)
            }
            (T::Val, a, b) => {
                let (ta_, pa) = self.par(a);
                let (tb_, pb) = self.par(b);
                let fim = self.b.create_block();
                self.b.append_block_param(fim, I64);
                self.b.append_block_param(fim, I64);
                let lento = self.b.create_block();
                if matches!(o, ADD | SUB | MUL) {
                    let bii = self.b.create_block();
                    let bt2 = self.b.create_block();
                    let bff = self.b.create_block();
                    let ia = self.b.ins().icmp_imm_s(IntCC::Equal, ta_, et::INT);
                    let ib = self.b.ins().icmp_imm_s(IntCC::Equal, tb_, et::INT);
                    let ii = self.b.ins().band(ia, ib);
                    self.b.ins().brif(ii, bii, &[], bt2, &[]);
                    self.b.switch_to_block(bii);
                    let (r, of) = match o {
                        ADD => self.b.ins().sadd_overflow(pa, pb),
                        SUB => self.b.ins().ssub_overflow(pa, pb),
                        _ => self.b.ins().smul_overflow(pa, pb),
                    };
                    let ti = self.i(et::INT);
                    self.b.ins().brif(of, lento, &[], fim, &[BlockArg::Value(ti), BlockArg::Value(r)]);
                    self.b.switch_to_block(bt2);
                    let da = self.b.ins().icmp_imm_s(IntCC::Equal, ta_, et::DEC);
                    let db = self.b.ins().icmp_imm_s(IntCC::Equal, tb_, et::DEC);
                    let dd = self.b.ins().band(da, db);
                    self.b.ins().brif(dd, bff, &[], lento, &[]);
                    self.b.switch_to_block(bff);
                    let x = self.b.ins().bitcast(F64, MemFlagsData::new(), pa);
                    let y = self.b.ins().bitcast(F64, MemFlagsData::new(), pb);
                    let r = match o {
                        ADD => self.b.ins().fadd(x, y),
                        SUB => self.b.ins().fsub(x, y),
                        _ => self.b.ins().fmul(x, y),
                    };
                    let z = self.b.ins().fsub(r, r);
                    let nao = self.b.ins().fcmp(FloatCC::Unordered, z, z);
                    let rp = self.b.ins().bitcast(I64, MemFlagsData::new(), r);
                    let td = self.i(et::DEC);
                    self.b.ins().brif(nao, lento, &[], fim, &[BlockArg::Value(td), BlockArg::Value(rp)]);
                } else {
                    self.b.ins().jump(lento, &[]);
                }
                self.b.switch_to_block(lento);
                let oi = self.i(o as i64);
                let st = self.chamar(h::galo_jit_binario as usize, &[self.ctx, oi, ta_, pa, tb_, pb]);
                self.recarregar();
                let err = self.b.create_block();
                let ok = self.b.create_block();
                self.b.ins().brif(st, err, &[], ok, &[]);
                self.b.switch_to_block(err);
                self.soltar(a);
                self.soltar(b);
                let p = self.pilha.clone();
                let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
                self.sair_erro(&p, vivos, k);
                self.b.switch_to_block(ok);
                let tt = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
                let tp = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
                self.b.ins().jump(fim, &[BlockArg::Value(tt), BlockArg::Value(tp)]);
                self.b.switch_to_block(fim);
                let rt = self.b.block_params(fim)[0];
                let rp = self.b.block_params(fim)[1];
                self.soltar(a);
                self.soltar(b);
                Ent::Val { tag: rt, pay: rp, dono: true, local: NENHUM }
            }
            _ => return Err(Recusa),
        };
        self.pilha.push(r);
        Ok(())
    }

    fn comparacao(&mut self, k: usize, o: u32) -> R<()> {
        use op::*;
        let antes = self.pilha.clone();
        let b = self.pop()?;
        let a = self.pop()?;
        let icc = |o: u32| match o {
            LT => IntCC::SignedLessThan,
            LE => IntCC::SignedLessThanOrEqual,
            GT => IntCC::SignedGreaterThan,
            GE => IntCC::SignedGreaterThanOrEqual,
            EQ => IntCC::Equal,
            _ => IntCC::NotEqual,
        };
        let fcc = |o: u32| match o {
            LT => FloatCC::LessThan,
            LE => FloatCC::LessThanOrEqual,
            GT => FloatCC::GreaterThan,
            GE => FloatCC::GreaterThanOrEqual,
            EQ => FloatCC::Equal,
            _ => FloatCC::NotEqual,
        };
        let r = match (o, a, b) {
            (IN, _, _) => None,
            (_, Ent::Int(x), Ent::Int(y)) => Some(self.b.ins().icmp(icc(o), x, y)),
            (_, Ent::Dec(_), Ent::Dec(_)) | (_, Ent::Int(_), Ent::Dec(_)) | (_, Ent::Dec(_), Ent::Int(_)) => {
                let x = self.decimal(a, k, &antes)?;
                let y = self.decimal(b, k, &antes)?;
                Some(self.b.ins().fcmp(fcc(o), x, y))
            }
            (EQ | NE, Ent::Bool(x), Ent::Bool(y)) => Some(self.b.ins().icmp(icc(o), x, y)),
            (EQ | NE, Ent::Nulo, Ent::Nulo) => Some(self.b.ins().iconst(I8, (o == EQ) as i64)),
            (EQ | NE, x, Ent::Nulo) | (EQ | NE, Ent::Nulo, x) if !matches!(x, Ent::Val { .. }) => {
                Some(self.b.ins().iconst(I8, (o == NE) as i64))
            }
            (EQ | NE, x @ Ent::Val { .. }, Ent::Nulo) | (EQ | NE, Ent::Nulo, x @ Ent::Val { .. }) => {
                let (t, _) = self.par(x);
                let r = self.b.ins().icmp_imm_s(icc(o), t, et::NULO);
                self.soltar(x);
                Some(r)
            }
            _ => None,
        };
        let r = match r {
            Some(r) => r,
            None => {
                // caminho geral, com atalhos para dois inteiros e dois decimais
                let (ta_, pa) = self.par(a);
                let (tb_, pb) = self.par(b);
                let fim = self.b.create_block();
                self.b.append_block_param(fim, I8);
                let lento = self.b.create_block();
                if o != IN {
                    let bii = self.b.create_block();
                    let bt2 = self.b.create_block();
                    let bff = self.b.create_block();
                    let ia = self.b.ins().icmp_imm_s(IntCC::Equal, ta_, et::INT);
                    let ib = self.b.ins().icmp_imm_s(IntCC::Equal, tb_, et::INT);
                    let ii = self.b.ins().band(ia, ib);
                    self.b.ins().brif(ii, bii, &[], bt2, &[]);
                    self.b.switch_to_block(bii);
                    let r = self.b.ins().icmp(icc(o), pa, pb);
                    self.b.ins().jump(fim, &[BlockArg::Value(r)]);
                    self.b.switch_to_block(bt2);
                    let da = self.b.ins().icmp_imm_s(IntCC::Equal, ta_, et::DEC);
                    let db = self.b.ins().icmp_imm_s(IntCC::Equal, tb_, et::DEC);
                    let dd = self.b.ins().band(da, db);
                    self.b.ins().brif(dd, bff, &[], lento, &[]);
                    self.b.switch_to_block(bff);
                    let x = self.b.ins().bitcast(F64, MemFlagsData::new(), pa);
                    let y = self.b.ins().bitcast(F64, MemFlagsData::new(), pb);
                    let r = self.b.ins().fcmp(fcc(o), x, y);
                    self.b.ins().jump(fim, &[BlockArg::Value(r)]);
                } else {
                    self.b.ins().jump(lento, &[]);
                }
                self.b.switch_to_block(lento);
                let oi = self.i(o as i64);
                let st = self.chamar(h::galo_jit_binario as usize, &[self.ctx, oi, ta_, pa, tb_, pb]);
                self.recarregar();
                let err = self.b.create_block();
                let ok = self.b.create_block();
                self.b.ins().brif(st, err, &[], ok, &[]);
                self.b.switch_to_block(err);
                self.soltar(a);
                self.soltar(b);
                let p = self.pilha.clone();
                let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
                self.sair_erro(&p, vivos, k);
                self.b.switch_to_block(ok);
                let r = self.tmp_bool();
                self.b.ins().jump(fim, &[BlockArg::Value(r)]);
                self.b.switch_to_block(fim);
                let r = self.b.block_params(fim)[0];
                self.soltar(a);
                self.soltar(b);
                r
            }
        };
        self.pilha.push(Ent::Bool(r));
        Ok(())
    }

    fn chamada(&mut self, k: usize, n: usize) -> R<bool> {
        if self.pilha.len() < n + 1 {
            return Err(Recusa);
        }
        let fd = self.pilha.len() - n - 1;
        let alvo = self.pilha[fd];
        if let Ent::Val { pay, dono: false, .. } = alvo {
            if n == 1 && self.intrinsecas.get(&pay) == Some(&Intrinseca::Raiz) {
                return self.raiz(k, fd);
            }
        }
        if !matches!(alvo, Ent::Val { .. }) {
            // não é função: o interpretador dá o erro
            let p = self.pilha.clone();
            self.sair(&p, Some(k), SAIU, 2 * k);
            return Ok(true);
        }
        // função pequena e pura vista na compilação: embutida (conferida pelo endereço)
        if let Ent::Val { tag: tc0, pay: pc0, .. } = alvo {
            if let Some(&arg) = self.globais_lidas.get(&pc0) {
                if let Some((viva, ptr, alvo_co)) = self.candidata_embutir(arg, fd, n) {
                    let eh_fun = self.b.ins().icmp_imm_s(IntCC::Equal, tc0, et::FUNCAO);
                    let mesma = self.b.ins().icmp_imm_s(IntCC::Equal, pc0, ptr);
                    let ok = self.b.ins().band(eh_fun, mesma);
                    if self.camada >= 2 && !self.an.lento_visto(k) {
                        // camada 2: supõe a mesma função; outra sai para o interpretador
                        let antes = self.pilha.clone();
                        let bemb = self.b.create_block();
                        let falha = self.b.create_block();
                        self.b.ins().brif(ok, bemb, &[], falha, &[]);
                        self.b.switch_to_block(falha);
                        self.b.set_cold_block(falha);
                        self.lento_vira_saida(k, &antes);
                        self.b.switch_to_block(bemb);
                        self.embutir(k, fd, &alvo_co)?;
                        let r = self.pop()?;
                        let r = self.perfilar(k, r);
                        self.pilha.push(r);
                        self.vivos.push(viva);
                        if self.an.raiz_chamada[k] {
                            return Ok(false);
                        }
                        self.ir_para(k + 1)?;
                        return Ok(true);
                    }
                    let bemb = self.b.create_block();
                    let bger = self.b.create_block();
                    self.b.ins().brif(ok, bemb, &[], bger, &[]);
                    let (pilha, tipos, regs) = (self.pilha.clone(), self.tipos.clone(), self.registros.clone());
                    let listas = self.listas.clone();
                    self.b.switch_to_block(bemb);
                    self.embutir(k, fd, &alvo_co)?;
                    let r = self.pop()?;
                    let r = self.perfilar(k, r);
                    self.pilha.push(r);
                    self.ir_para(k + 1)?;
                    self.vivos.push(viva);
                    self.b.switch_to_block(bger);
                    self.pilha = pilha;
                    self.tipos = tipos;
                    self.registros = regs;
                    self.listas = listas;
                }
            }
        }
        // camada 2: função conhecida (global vista na compilação), chamada direto com constantes
        let conhecida = match alvo {
            Ent::Val { tag, pay, dono: false, .. } if self.camada >= 2 && !self.an.lento_visto(k) => {
                let arg = self.globais_lidas.get(&pay).copied();
                arg.and_then(|arg| self.funcao_conhecida(arg, n)).map(|c| (tag, pay, c))
            }
            _ => None,
        };
        if let (Some((tc0, pc0, c)), Some(lv)) = (conhecida, super::layout_vec()) {
            return self.chamada_conhecida(k, fd, n, tc0, pc0, c, lv);
        }
        // só a função e os argumentos vão para o quadro (é lá que a função chamada os lê); o resto
        // fica em registradores e só vai para o quadro se a chamada sair para o interpretador ou
        // der erro (a função chamada não enxerga este quadro)
        for d in fd..self.pilha.len() {
            let e = self.possuir(self.pilha[d]);
            self.pilha[d] = e;
            let (tag, pay) = self.par(e);
            let off = self.off_pilha(d);
            self.gravar_par(off, tag, pay);
        }
        let abaixo: Vec<Ent> = self.pilha[..fd].to_vec();
        let (tc, cl) = self.par(self.pilha[fd]);
        let bn = self.b.create_block();
        let bs = self.b.create_block();
        let outro = self.b.create_block();
        let bf = self.b.create_block();
        let lento = self.b.create_block();
        let err = self.b.create_block();
        let ok = self.b.create_block();
        self.b.append_block_param(ok, I64);
        self.b.append_block_param(ok, I64);
        let nat = self.b.ins().icmp_imm_s(IntCC::Equal, tc, et::NATIVA);
        self.b.ins().brif(nat, bn, &[], outro, &[]);
        self.b.switch_to_block(outro);
        let fun = self.b.ins().icmp_imm_s(IntCC::Equal, tc, et::FUNCAO);
        self.b.ins().brif(fun, bf, &[], bs, &[]);
        // função GALO compilada: chamada direta; senão (ou sem espaço...), pela função de apoio
        self.b.switch_to_block(bf);
        match super::layout_vec() {
            Some(lv) => self.chamada_direta(fd, n, cl, lv, lento, ok, err),
            None => {
                self.b.ins().jump(lento, &[]);
            }
        }
        // pela função de apoio: empilha o quadro e executa (compilada ou não); 3 = não deu
        // (aninhamento demais...): o interpretador faz a chamada
        self.b.switch_to_block(lento);
        let fdv = self.i(fd as i64);
        let nv = self.i(n as i64);
        let kv = self.i(k as i64);
        let st = self.chamar(h::galo_jit_chamar as usize, &[self.ctx, fdv, nv, kv]);
        self.recarregar();
        let tres = self.b.ins().icmp_imm_s(IntCC::Equal, st, 3);
        let bf2 = self.b.create_block();
        self.b.ins().brif(tres, bs, &[], bf2, &[]);
        self.b.switch_to_block(bf2);
        let bf3 = self.b.create_block();
        self.b.ins().brif(st, err, &[], bf3, &[]);
        self.b.switch_to_block(bf3);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let pp = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(ok, &[BlockArg::Value(t), BlockArg::Value(pp)]);
        // outra coisa: o interpretador faz a chamada (ou dá o erro) e volta em k + 1
        self.b.switch_to_block(bs);
        let alt = self.pilha.len();
        self.sair_bruto(&abaixo, alt, SAIU, 2 * k);
        // função interna: a função de apoio chama, consome a função e os argumentos
        self.b.switch_to_block(bn);
        let fdv = self.i(fd as i64);
        let nv = self.i(n as i64);
        let kv = self.ctx_i64(k as i64);
        let st = self.chamar(h::galo_jit_nativa as usize, &[self.ctx, fdv, nv, kv]);
        self.recarregar();
        let bn2 = self.b.create_block();
        self.b.ins().brif(st, err, &[], bn2, &[]);
        self.b.switch_to_block(bn2);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let pp = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(ok, &[BlockArg::Value(t), BlockArg::Value(pp)]);
        self.pilha.truncate(fd);
        self.b.switch_to_block(err);
        // a função e os argumentos já foram consumidos; o que está abaixo vai para o quadro
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&abaixo, vivos, k);
        self.b.switch_to_block(ok);
        let tag = self.b.block_params(ok)[0];
        let pay = self.b.block_params(ok)[1];
        let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
        self.pilha.push(e);
        self.ir_para(k + 1)?;
        Ok(true)
    }

    /// A global `arg` guarda (na compilação) uma função que pode ser embutida com os argumentos
    /// que estão na pilha: devolve a função (para mantê-la viva), o endereço e o código.
    fn candidata_embutir(&self, arg: usize, fd: usize, n: usize) -> Option<(crate::valores::Valor, i64, std::rc::Rc<Codigo>)> {
        let slot = *self.lig.slots.get(arg)?;
        let v = self.lig.globais.ler(slot);
        let c = match &v {
            crate::valores::Valor::Funcao(c) => c.clone(),
            _ => return None,
        };
        let args: Vec<T> = self.pilha[fd + 1..fd + 1 + n].iter().map(|e| tipo_de(*e)).collect();
        if !args.iter().all(|t| t.registrador()) {
            return None;
        }
        embutivel(&c.code, &args)?;
        let w: [u64; 2] = unsafe { std::mem::transmute_copy(&v) };
        Some((v.clone(), w[1] as i64, c.code.clone()))
    }

    /// Corpo de uma função embutida (ver `embutivel`), com os argumentos que estão na pilha. As
    /// conferências que falham saem para o interpretador na própria chamada (instrução `k`), que
    /// a refaz.
    fn embutir(&mut self, k: usize, fd: usize, alvo: &Codigo) -> R<()> {
        use op::*;
        let antes = self.pilha.clone();
        let args: Vec<Ent> = self.pilha[fd + 1..].to_vec();
        let chamador = std::mem::take(&mut self.pilha);
        self.regiao = Some((k, antes));
        self.adiado = None;
        self.adiado_f = None;
        let mut resultado = None;
        for j in 0..(alvo.code.len() / 2).min(64) {
            let (o, a) = (alvo.code[2 * j], alvo.code[2 * j + 1] as usize);
            match o {
                LOAD_LOCAL => self.pilha.push(*args.get(a).ok_or(Recusa)?),
                CONST => {
                    let e = match alvo.consts.get(a) {
                        Some(Const::V(crate::valores::Valor::Int(x))) => Ent::Int(self.i(*x)),
                        Some(Const::V(crate::valores::Valor::Dec(x))) => Ent::Dec(self.b.ins().f64const(*x)),
                        Some(Const::V(crate::valores::Valor::Bool(x))) => Ent::Bool(self.b.ins().iconst(I8, *x as i64)),
                        Some(Const::V(crate::valores::Valor::Nulo)) => Ent::Nulo,
                        _ => return Err(Recusa),
                    };
                    self.pilha.push(e);
                }
                ADD | SUB | MUL | DIV | IDIV | MOD => self.aritmetica(k, o)?,
                LT | LE | GT | GE | EQ | NE => self.comparacao(k, o)?,
                NEG => {
                    let e = self.pop()?;
                    let r = match e {
                        Ent::Int(v) => {
                            let z = self.i(0);
                            let (r, of) = self.b.ins().ssub_overflow(z, v);
                            let p = self.pilha.clone();
                            self.adiar(of, k, &p);
                            Ent::Int(r)
                        }
                        Ent::Dec(v) => Ent::Dec(self.b.ins().fneg(v)),
                        _ => return Err(Recusa),
                    };
                    self.pilha.push(r);
                }
                POS => {}
                NOT => {
                    let e = self.pop()?;
                    match e {
                        Ent::Bool(b) => {
                            let r = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0);
                            self.pilha.push(Ent::Bool(r));
                        }
                        _ => return Err(Recusa),
                    }
                }
                RETURN => {
                    resultado = Some(self.pop()?);
                    break;
                }
                _ => return Err(Recusa),
            }
        }
        let r = resultado.ok_or(Recusa)?;
        self.fechar_regiao();
        self.pilha = chamador;
        let f = self.pilha[fd];
        self.pilha.truncate(fd);
        self.soltar(f);
        self.pilha.push(r);
        Ok(())
    }

    /// Chamada direta de uma função GALO compilada: confere (senão vai para `lento`), empilha o
    /// quadro da VM, monta o contexto dela numa área da pilha nativa e chama o código dela. No
    /// `retorne`, desempilha o quadro aqui mesmo e segue para `ok` com o resultado; noutros casos
    /// (saiu para o interpretador, erro, recusou a entrada) a função de apoio termina a chamada.
    #[allow(clippy::too_many_arguments)]
    fn chamada_direta(&mut self, fd: usize, n: usize, cl: Value, lv: super::LayoutVec, lento: Block, ok: Block, err: Block) {
        self.chamada_direta_de(fd, n, cl, None, lv, lento, ok, err)
    }

    /// A global `arg` guarda (na compilação) uma função GALO que pode ser chamada direto com `n`
    /// argumentos (sem tipos a conferir nem padrões a preencher).
    fn funcao_conhecida(&mut self, arg: usize, n: usize) -> Option<Conhecida> {
        let slot = *self.lig.slots.get(arg)?;
        let v = self.lig.globais.ler(slot);
        let c = match &v {
            crate::valores::Valor::Funcao(c) => c.clone(),
            _ => return None,
        };
        let e = c.code.entrada();
        if e.nparams != n || e.typed {
            return None;
        }
        // o Valor::Funcao guarda o endereço do bloco do Rc (as contagens vêm antes do valor)
        let w: [u64; 2] = unsafe { std::mem::transmute_copy(&v) };
        let k = Conhecida {
            clo: w[1] as i64,
            code: std::rc::Rc::as_ptr(&c.code) as i64,
            extras: e.extras,
            espaco: e.espaco?,
            nlocais: c.code.nlocals,
            lig: std::rc::Rc::as_ptr(&c.lig) as i64,
        };
        // comparada pelo endereço: precisa continuar viva enquanto o código existir
        self.vivos.push(v);
        Some(k)
    }

    /// CALL de uma função conhecida (`funcao_conhecida`): confere que a global ainda guarda essa
    /// função (senão sai para o interpretador e conta a falha) e chama direto; os outros casos
    /// (sem código compilado, aninhamento demais...) vão pela função de apoio.
    #[allow(clippy::too_many_arguments)]
    fn chamada_conhecida(&mut self, k: usize, fd: usize, n: usize, tc0: Value, pc0: Value, c: Conhecida, lv: super::LayoutVec) -> R<bool> {
        let antes = self.pilha.clone();
        let eh_fun = self.b.ins().icmp_imm_s(IntCC::Equal, tc0, et::FUNCAO);
        let mesma = self.b.ins().icmp_imm_s(IntCC::Equal, pc0, c.clo);
        let ok0 = self.b.ins().band(eh_fun, mesma);
        let falha = self.b.create_block();
        let segue = self.b.create_block();
        self.b.ins().brif(ok0, segue, &[], falha, &[]);
        self.b.switch_to_block(falha);
        self.b.set_cold_block(falha);
        self.lento_vira_saida(k, &antes);
        self.b.switch_to_block(segue);
        // a função vai para o quadro com uma referência a mais (o quadro passa a ser dono); os
        // argumentos, como na chamada comum
        let mf = MemFlagsData::new();
        let cl = self.i(c.clo);
        let forte = self.b.ins().load(I64, mf, cl, 0);
        let forte1 = self.b.ins().iadd_imm_s(forte, 1);
        self.b.ins().store(mf, forte1, cl, 0);
        let tf = self.i(et::FUNCAO);
        let off = self.off_pilha(fd);
        self.gravar_par(off, tf, cl);
        self.pilha[fd] = Ent::Val { tag: tf, pay: cl, dono: true, local: NENHUM };
        for d in fd + 1..self.pilha.len() {
            let e = self.possuir(self.pilha[d]);
            self.pilha[d] = e;
            let (tag, pay) = self.par(e);
            let off = self.off_pilha(d);
            self.gravar_par(off, tag, pay);
        }
        let abaixo: Vec<Ent> = self.pilha[..fd].to_vec();
        let lento = self.b.create_block();
        let err = self.b.create_block();
        let bs = self.b.create_block();
        let ok = self.b.create_block();
        self.b.append_block_param(ok, I64);
        self.b.append_block_param(ok, I64);
        self.chamada_direta_de(fd, n, cl, Some(c), lv, lento, ok, err);
        // pela função de apoio (3: o interpretador faz a chamada)
        self.b.switch_to_block(lento);
        self.b.set_cold_block(lento);
        let fdv = self.i(fd as i64);
        let nv = self.i(n as i64);
        let kv = self.i(k as i64);
        let st = self.chamar(h::galo_jit_chamar as usize, &[self.ctx, fdv, nv, kv]);
        self.recarregar();
        let tres = self.b.ins().icmp_imm_s(IntCC::Equal, st, 3);
        let b2 = self.b.create_block();
        self.b.ins().brif(tres, bs, &[], b2, &[]);
        self.b.switch_to_block(b2);
        let b3 = self.b.create_block();
        self.b.ins().brif(st, err, &[], b3, &[]);
        self.b.switch_to_block(b3);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let pp = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(ok, &[BlockArg::Value(t), BlockArg::Value(pp)]);
        self.b.switch_to_block(bs);
        let alt = self.pilha.len();
        self.sair_bruto(&abaixo, alt, SAIU, 2 * k);
        self.pilha.truncate(fd);
        self.b.switch_to_block(err);
        let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
        self.sair_erro(&abaixo, vivos, k);
        self.b.switch_to_block(ok);
        let tag = self.b.block_params(ok)[0];
        let pay = self.b.block_params(ok)[1];
        let e = self.perfilar(k, Ent::Val { tag, pay, dono: true, local: NENHUM });
        self.pilha.push(e);
        self.ir_para(k + 1)?;
        Ok(true)
    }

    /// Chamada direta (ver `chamada_direta`); com `conhecida`, o que viria da função é constante.
    #[allow(clippy::too_many_arguments)]
    fn chamada_direta_de(&mut self, fd: usize, n: usize, cl: Value, conhecida: Option<Conhecida>, lv: super::LayoutVec, lento: Block, ok: Block, err: Block) {
        use super::{Compilado, EstadoJit, OFF_BASE, OFF_CODE, OFF_FI, OFF_NLOCAIS, OFF_RC_VALOR, OFF_VM};
        use crate::bytecode::Codigo;
        use crate::valores::Closure;
        use crate::vm::{Quadro, Vm};
        use std::mem::{offset_of, size_of};
        let mf = MemFlagsData::new();
        let nl = self.nl as i64;
        let vmv = self.b.ins().load(I64, self.mf, self.ctx, OFF_VM);
        let seguir = |g: &mut Self, ruim: Value| {
            let b = g.b.create_block();
            g.b.ins().brif(ruim, lento, &[], b, &[]);
            g.b.switch_to_block(b);
        };
        let off_jit = (offset_of!(Codigo, jit) + offset_of!(EstadoJit, compilado)) as i32;
        // a função tem código compilado, sem tipos a conferir e com o número certo de argumentos?
        // (conhecida: só o código compilado, que pode mudar, é lido)
        let (comp, co_rc) = match conhecida {
            Some(c) => {
                let a = self.i(c.code);
                (self.b.ins().load(I64, mf, a, off_jit), None)
            }
            None => {
                let co_rc = self.b.ins().load(I64, mf, cl, OFF_RC_VALOR + offset_of!(Closure, code) as i32);
                (self.b.ins().load(I64, mf, co_rc, OFF_RC_VALOR + off_jit), Some(co_rc))
            }
        };
        let nulo = self.b.ins().icmp_imm_s(IntCC::Equal, comp, 0);
        seguir(self, nulo);
        if conhecida.is_none() {
            let pp = self.b.ins().load(I64, mf, comp, offset_of!(Compilado, perfil) as i32);
            let rec = self.b.ins().load(I64, mf, pp, super::PERFIL_RECOMPILAR);
            seguir(self, rec);
            let np = self.b.ins().load(I64, mf, comp, offset_of!(Compilado, nparams) as i32);
            let difere = self.b.ins().icmp_imm_s(IntCC::NotEqual, np, n as i64);
            seguir(self, difere);
            let tip = self.b.ins().load(I64, mf, comp, offset_of!(Compilado, tipado) as i32);
            seguir(self, tip);
        }
        let off_anin = offset_of!(Vm, jit_aninhamento) as i32;
        let anin = self.b.ins().load(I64, mf, vmv, off_anin);
        let fundo = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, anin, h::MAX_ANINHAMENTO as i64);
        seguir(self, fundo);
        let off_fr = offset_of!(Vm, frames) as i32;
        let flen = self.b.ins().load(I64, mf, vmv, off_fr + lv.len);
        let fcap = self.b.ins().load(I64, mf, vmv, off_fr + lv.cap);
        let cheio = self.b.ins().icmp(IntCC::Equal, flen, fcap);
        seguir(self, cheio);
        let maxf = self.b.ins().load(I64, mf, vmv, offset_of!(Vm, max_frames) as i32);
        let fundo2 = self.b.ins().icmp(IntCC::SignedGreaterThanOrEqual, flen, maxf);
        seguir(self, fundo2);
        let base = self.b.ins().load(I64, self.mf, self.ctx, OFF_BASE);
        let base2 = self.b.ins().iadd_imm_s(base, nl + fd as i64 + 1);
        let esp = match conhecida {
            Some(c) => self.i(c.espaco as i64),
            None => self.b.ins().load(I64, mf, comp, offset_of!(Compilado, espaco) as i32),
        };
        let off_pi = offset_of!(Vm, pilha) as i32;
        let pcap = self.b.ins().load(I64, mf, vmv, off_pi + lv.cap);
        let precisa0 = self.b.ins().iadd(base2, esp);
        let precisa = self.b.ins().iadd_imm_s(precisa0, n as i64 + 2);
        let falta = self.b.ins().icmp(IntCC::UnsignedLessThan, pcap, precisa);
        seguir(self, falta);
        // daqui em diante a chamada é feita aqui
        let q = self.q();
        let q2 = self.b.ins().iadd_imm_s(q, 16 * (nl + fd as i64 + 1));
        // variáveis locais além dos parâmetros começam nulas
        if let Some(c) = conhecida.filter(|c| c.extras <= 16) {
            let t0 = self.i(et::NULO);
            for i in 0..c.extras {
                self.b.ins().store(mf, t0, q2, 16 * (n + i) as i32);
            }
        } else {
            let ex = match conhecida {
                Some(c) => self.i(c.extras as i64),
                None => self.b.ins().load(I64, mf, comp, offset_of!(Compilado, extras) as i32),
            };
            let cab = self.b.create_block();
            self.b.append_block_param(cab, I64);
            let corpo = self.b.create_block();
            let saida = self.b.create_block();
            let zero = self.i(0);
            self.b.ins().jump(cab, &[BlockArg::Value(zero)]);
            self.b.switch_to_block(cab);
            let i = self.b.block_params(cab)[0];
            let fim = self.b.ins().icmp(IntCC::SignedGreaterThanOrEqual, i, ex);
            self.b.ins().brif(fim, saida, &[], corpo, &[]);
            self.b.switch_to_block(corpo);
            let desl = self.b.ins().imul_imm_s(i, 16);
            let pos = self.b.ins().iadd(q2, desl);
            let t0 = self.i(et::NULO);
            self.b.ins().store(mf, t0, pos, 16 * n as i32);
            let i1 = self.b.ins().iadd_imm_s(i, 1);
            self.b.ins().jump(cab, &[BlockArg::Value(i1)]);
            self.b.switch_to_block(saida);
        }
        // empilha o quadro (a função passa da pilha para ele; o lugar dela fica nulo)
        let fptr = self.b.ins().load(I64, mf, vmv, off_fr + lv.ptr);
        let desl = self.b.ins().imul_imm_s(flen, size_of::<Quadro>() as i64);
        let qd = self.b.ins().iadd(fptr, desl);
        let zero = self.i(0);
        let ini = self.b.ins().iadd_imm_s(base2, -1);
        self.b.ins().store(mf, cl, qd, offset_of!(Quadro, func) as i32);
        self.b.ins().store(mf, zero, qd, offset_of!(Quadro, pc) as i32);
        self.b.ins().store(mf, base2, qd, offset_of!(Quadro, base) as i32);
        self.b.ins().store(mf, ini, qd, offset_of!(Quadro, inicio) as i32);
        let flen1 = self.b.ins().iadd_imm_s(flen, 1);
        self.b.ins().store(mf, flen1, vmv, off_fr + lv.len);
        let t0 = self.i(et::NULO);
        let off_fd = self.off_pilha(fd);
        self.b.ins().store(mf, t0, q, off_fd);
        let nl2 = match conhecida {
            Some(c) => self.i(c.nlocais as i64),
            None => self.b.ins().load(I64, mf, comp, offset_of!(Compilado, nlocais) as i32),
        };
        let topo2 = self.b.ins().iadd(base2, nl2);
        self.b.ins().store(mf, topo2, vmv, off_pi + lv.len);
        let anin1 = self.b.ins().iadd_imm_s(anin, 1);
        self.b.ins().store(mf, anin1, vmv, off_anin);
        // contexto da função chamada
        let tam = size_of::<super::Ctx>() as u32;
        let slot = self.b.create_sized_stack_slot(cranelift_codegen::ir::StackSlotData::new(
            cranelift_codegen::ir::StackSlotKind::ExplicitSlot,
            tam,
            3,
        ));
        let c2 = self.b.ins().stack_addr(I64, slot, 0);
        let (code2, lig2) = match (conhecida, co_rc) {
            (Some(c), _) => (self.i(c.code), self.i(c.lig)),
            (None, Some(co_rc)) => {
                let code2 = self.b.ins().iadd_imm_s(co_rc, OFF_RC_VALOR as i64);
                let lig_rc = self.b.ins().load(I64, mf, cl, OFF_RC_VALOR + offset_of!(Closure, lig) as i32);
                (code2, self.b.ins().iadd_imm_s(lig_rc, OFF_RC_VALOR as i64))
            }
            _ => unreachable!(),
        };
        self.b.ins().store(mf, q2, c2, OFF_QUADRO);
        self.b.ins().store(mf, vmv, c2, OFF_VM);
        self.b.ins().store(mf, code2, c2, OFF_CODE);
        self.b.ins().store(mf, base2, c2, OFF_BASE);
        self.b.ins().store(mf, flen, c2, OFF_FI);
        self.b.ins().store(mf, nl2, c2, OFF_NLOCAIS);
        self.b.ins().store(mf, lig2, c2, OFF_LIG);
        let fp = self.b.ins().load(I64, mf, comp, offset_of!(Compilado, func) as i32);
        let sig = {
            let mut s = Signature::new(self.cc);
            s.params.push(AbiParam::new(I64));
            s.params.push(AbiParam::new(I32));
            s.returns.push(AbiParam::new(I32));
            self.b.import_signature(s)
        };
        let e0 = self.b.ins().iconst(I32, 0);
        for c in self.listas.iter_mut() {
            *c = None;
        }
        let chamada = self.b.ins().call_indirect(sig, fp, &[c2, e0]);
        let st = self.b.inst_results(chamada)[0];
        let anin2 = self.b.ins().load(I64, mf, vmv, off_anin);
        let anin3 = self.b.ins().iadd_imm_s(anin2, -1);
        self.b.ins().store(mf, anin3, vmv, off_anin);
        // a pilha da VM pode ter mudado de lugar
        let pptr = self.b.ins().load(I64, mf, vmv, off_pi + lv.ptr);
        let desl = self.b.ins().imul_imm_s(base, 16);
        let qn = self.b.ins().iadd(pptr, desl);
        self.b.ins().store(self.mf, qn, self.ctx, OFF_QUADRO);
        self.b.def_var(self.vq, qn);
        let retornou = self.b.ins().icmp_imm_s(IntCC::Equal, st, RETORNOU as i64);
        let bret = self.b.create_block();
        let boutro = self.b.create_block();
        self.b.ins().brif(retornou, bret, &[], boutro, &[]);
        // retorno: desempilha o quadro, libera as variáveis da função chamada e a referência a ela
        self.b.switch_to_block(bret);
        let rt = self.b.ins().load(I64, mf, c2, OFF_TMP);
        let rp = self.b.ins().load(I64, mf, c2, OFF_TMP + 8);
        self.b.ins().store(mf, flen, vmv, off_fr + lv.len);
        let off_tr = offset_of!(Vm, tratadores) as i32;
        let tl = self.b.ins().load(I64, mf, vmv, off_tr + lv.len);
        let tem = self.b.ins().icmp_imm_s(IntCC::NotEqual, tl, 0);
        self.se(tem, |g| {
            g.chamar(h::galo_jit_cortar_tratadores as usize, &[g.ctx, flen]);
        });
        let q2n = self.b.ins().iadd_imm_s(qn, 16 * (nl + fd as i64 + 1));
        if let Some(c) = conhecida.filter(|c| c.nlocais <= 16) {
            // função conhecida: as variáveis dela, uma a uma
            for i in 0..c.nlocais {
                let t = self.b.ins().load(I64, mf, q2n, 16 * i as i32);
                let pv = self.b.ins().load(I64, mf, q2n, 16 * i as i32 + 8);
                self.soltar_par(t, pv);
            }
        } else {
            let cab = self.b.create_block();
            self.b.append_block_param(cab, I64);
            let corpo = self.b.create_block();
            let saida = self.b.create_block();
            let zero = self.i(0);
            self.b.ins().jump(cab, &[BlockArg::Value(zero)]);
            self.b.switch_to_block(cab);
            let i = self.b.block_params(cab)[0];
            let fim = self.b.ins().icmp(IntCC::SignedGreaterThanOrEqual, i, nl2);
            self.b.ins().brif(fim, saida, &[], corpo, &[]);
            self.b.switch_to_block(corpo);
            let desl = self.b.ins().imul_imm_s(i, 16);
            let pos = self.b.ins().iadd(q2n, desl);
            let t = self.b.ins().load(I64, mf, pos, 0);
            let pv = self.b.ins().load(I64, mf, pos, 8);
            self.soltar_par(t, pv);
            let i1 = self.b.ins().iadd_imm_s(i, 1);
            self.b.ins().jump(cab, &[BlockArg::Value(i1)]);
            self.b.switch_to_block(saida);
        }
        let topo = self.b.ins().iadd_imm_s(base, nl);
        self.b.ins().store(mf, topo, vmv, off_pi + lv.len);
        // a referência do quadro à função
        let forte = self.b.ins().load(I64, mf, cl, 0);
        let ultima = self.b.ins().icmp_imm_s(IntCC::Equal, forte, 1);
        let bult = self.b.create_block();
        let bdec = self.b.create_block();
        self.b.ins().brif(ultima, bult, &[], bdec, &[]);
        self.b.switch_to_block(bult);
        let tf = self.i(et::FUNCAO);
        self.chamar(h::galo_jit_soltar as usize, &[tf, cl]);
        self.b.ins().jump(ok, &[BlockArg::Value(rt), BlockArg::Value(rp)]);
        self.b.switch_to_block(bdec);
        let forte1 = self.b.ins().iadd_imm_s(forte, -1);
        self.b.ins().store(mf, forte1, cl, 0);
        self.b.ins().jump(ok, &[BlockArg::Value(rt), BlockArg::Value(rp)]);
        // saiu para o interpretador, deu erro ou recusou: a função de apoio termina a chamada
        self.b.switch_to_block(boutro);
        let st64 = self.b.ins().uextend(I64, st);
        let st2 = self.chamar(h::galo_jit_terminar as usize, &[self.ctx, c2, st64, flen]);
        self.recarregar();
        let bok = self.b.create_block();
        self.b.ins().brif(st2, err, &[], bok, &[]);
        self.b.switch_to_block(bok);
        let t = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP);
        let pp = self.b.ins().load(I64, self.mf, self.ctx, OFF_TMP + 8);
        self.b.ins().jump(ok, &[BlockArg::Value(t), BlockArg::Value(pp)]);
    }

    fn nova_faixa(&mut self, d: usize, a: Value, f: Value, p: Value, acabou: Value) {
        self.b.def_var(self.fa[d], a);
        self.b.def_var(self.ff[d], f);
        self.b.def_var(self.fp[d], p);
        self.b.def_var(self.fz[d], acabou);
        self.pilha.push(Ent::Faixa(d));
    }

    fn faixa(&mut self, k: usize, tem_passo: bool) -> R<()> {
        let n = if tem_passo { 3 } else { 2 };
        if self.pilha.len() < n {
            return Err(Recusa);
        }
        let d0 = self.pilha.len() - n;
        let inteiros = self.pilha[d0..].iter().all(|e| matches!(e, Ent::Int(_) | Ent::Val { .. }));
        if inteiros {
            let antes = self.pilha.clone();
            let passo = if tem_passo { Some(self.pop()?) } else { None };
            let fim = self.pop()?;
            let ini = self.pop()?;
            let a = self.inteiro(ini, k, &antes)?;
            let f = self.inteiro(fim, k, &antes)?;
            let p = match passo {
                Some(e) => {
                    let p = self.inteiro(e, k, &antes)?;
                    let zero = self.b.ins().icmp_imm_s(IntCC::Equal, p, 0);
                    self.sair_se(zero, k, &antes);
                    p
                }
                None => {
                    let c = self.b.ins().icmp(IntCC::SignedLessThanOrEqual, a, f);
                    let um = self.i(1);
                    let menos = self.i(-1);
                    self.b.ins().select(c, um, menos)
                }
            };
            let z = self.b.ins().iconst(I8, 0);
            self.nova_faixa(d0, a, f, p, z);
            return Ok(());
        }
        // caminho geral: os valores vão para o quadro e a função de apoio monta o iterador
        for d in d0..self.pilha.len() {
            let e = self.possuir(self.pilha[d]);
            let (tag, pay) = self.par(e);
            let off = self.off_pilha(d);
            self.gravar_par(off, tag, pay);
        }
        self.pilha.truncate(d0);
        let dv = self.i(d0 as i64);
        let pv = self.i(tem_passo as i64);
        let st = self.chamar(h::galo_jit_faixa_geral as usize, &[self.ctx, dv, pv]);
        self.recarregar();
        self.erro_se(st, k);
        let r = self.tmp(0);
        self.pilha.push(r);
        Ok(())
    }

    fn repita(&mut self, k: usize) -> R<()> {
        let e = *self.pilha.last().ok_or(Recusa)?;
        let d = self.pilha.len() - 1;
        if matches!(e, Ent::Int(_) | Ent::Val { .. }) {
            let antes = self.pilha.clone();
            self.pilha.pop();
            let n = self.inteiro(e, k, &antes)?;
            let zero = self.i(0);
            let pos = self.b.ins().smax(n, zero);
            let fim = self.b.ins().iadd_imm_s(pos, -1);
            let acabou = self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, n, 0);
            let um = self.i(1);
            self.nova_faixa(d, zero, fim, um, acabou);
            return Ok(());
        }
        self.pilha.pop();
        let (tag, pay) = self.par(e);
        let st = self.chamar(h::galo_jit_repita as usize, &[self.ctx, tag, pay]);
        self.recarregar();
        self.soltar(e);
        self.erro_se(st, k);
        let r = self.tmp(0);
        self.pilha.push(r);
        Ok(())
    }

    fn proximo(&mut self, k: usize, dois: bool, alvo: usize) -> R<()> {
        let it = *self.pilha.last().ok_or(Recusa)?;
        let d = self.pilha.len() - 1;
        match it {
            Ent::Faixa(df) if !dois && df == d => {
                let acabou = self.b.use_var(self.fz[d]);
                let bfim = self.b.create_block();
                let bt = self.b.create_block();
                self.b.ins().brif(acabou, bfim, &[], bt, &[]);
                self.b.switch_to_block(bt);
                let atual = self.b.use_var(self.fa[d]);
                let fim = self.b.use_var(self.ff[d]);
                let passo = self.b.use_var(self.fp[d]);
                let sobe = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, passo, 0);
                let le = self.b.ins().icmp(IntCC::SignedLessThanOrEqual, atual, fim);
                let ge = self.b.ins().icmp(IntCC::SignedGreaterThanOrEqual, atual, fim);
                let ok = self.b.ins().select(sobe, le, ge);
                let bitem = self.b.create_block();
                self.b.ins().brif(ok, bitem, &[], bfim, &[]);
                self.b.switch_to_block(bitem);
                let (prox, of) = self.b.ins().sadd_overflow(atual, passo);
                let novo = self.b.ins().select(of, atual, prox);
                self.b.def_var(self.fa[d], novo);
                self.b.def_var(self.fz[d], of);
                let tipos = self.tipos.clone();
                let base = self.pilha.clone();
                self.pilha.push(Ent::Int(atual));
                self.ir_para(k + 1)?;
                self.b.switch_to_block(bfim);
                self.tipos = tipos;
                self.pilha = base;
                let f = self.pilha.pop().ok_or(Recusa)?;
                self.soltar(f);
                self.ir_para(alvo)
            }
            Ent::Val { tag, pay, .. } => {
                let dv = self.i(dois as i64);
                let st = self.chamar(h::galo_jit_proximo as usize, &[self.ctx, tag, pay, dv]);
                self.recarregar();
                // 0: item(s) em tmp; 1: acabou; 2: erro
                let bitem = self.b.create_block();
                let bnao = self.b.create_block();
                self.b.ins().brif(st, bnao, &[], bitem, &[]);
                let tipos = self.tipos.clone();
                let base = self.pilha.clone();
                self.b.switch_to_block(bitem);
                let r0 = self.tmp(0);
                let r0 = if dois { r0 } else { self.perfilar(k, r0) };
                self.pilha.push(r0);
                if dois {
                    let r1 = self.tmp(1);
                    self.pilha.push(r1);
                }
                self.ir_para(k + 1)?;
                self.b.switch_to_block(bnao);
                self.tipos = tipos;
                self.pilha = base;
                let err = self.b.create_block();
                let bfim = self.b.create_block();
                let e2 = self.b.ins().icmp_imm_s(IntCC::Equal, st, 2);
                self.b.ins().brif(e2, err, &[], bfim, &[]);
                self.b.switch_to_block(err);
                let p = self.pilha.clone();
                let vivos = if self.an.todas_vivas { None } else { Some(usize::MAX) };
                self.sair_erro(&p, vivos, k);
                self.b.switch_to_block(bfim);
                let f = self.pilha.pop().ok_or(Recusa)?;
                self.soltar(f);
                self.ir_para(alvo)
            }
            _ => Err(Recusa),
        }
    }
}

/// A global `arg` é a função interna `raiz`, sem nenhuma global com o mesmo nome (na compilação).
pub fn global_e_raiz(lig: &crate::bytecode::Ligacao, arg: usize) -> bool {
    let slot = match lig.slots.get(arg) {
        Some(&s) => s,
        None => return false,
    };
    if !matches!(lig.globais.ler(slot), crate::valores::Valor::SemValor) {
        return false;
    }
    matches!(lig.internas.get(arg), Some(Some(crate::valores::Valor::Nativa(n))) if n.name == "raiz")
}

fn tipo_de(e: Ent) -> T {
    match e {
        Ent::Int(_) => T::Int,
        Ent::Dec(_) => T::Dec,
        Ent::Bool(_) => T::Bool,
        Ent::Nulo => T::Nulo,
        Ent::Val { .. } => T::Val,
        Ent::Faixa(_) => T::Faixa,
    }
}
