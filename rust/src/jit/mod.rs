//! JIT: compila para código de máquina as funções (e laços) que rodam muitas vezes.
//!
//! O interpretador continua sendo a base: conta as voltas de laço e as chamadas de cada função e,
//! quando passam de um limite, pede a compilação (`aquecer`). O código gerado (com o Cranelift)
//! usa o mesmo quadro de pilha da VM: as variáveis locais ficam nos mesmos lugares e, quando o
//! código compilado não sabe ou não deve continuar (chamada a uma função GALO, `retorne`, um
//! estouro de inteiro, uma instrução rara), ele grava na pilha o que estava nos registradores e
//! devolve ao interpretador a instrução onde continuar. O interpretador volta a entrar no código
//! compilado no começo da função, no cabeçalho dos laços e logo depois das chamadas.
//!
//! Valores: inteiros, decimais e booleanos de tipo conhecido ficam soltos em registradores; o
//! resto anda como o par (tipo, conteúdo) do `Valor`, com a contagem de referências feita como no
//! interpretador (funções `galo_jit_*` em `ajuda.rs`).
//!
//! `GALO_JIT=0` desliga; `GALO_JIT=sempre` compila na primeira chamada ou volta de laço (testes);
//! `GALO_JIT=<n>` muda o limite.

mod ajuda;
mod analise;
mod gerar;
mod memoria;

use crate::bytecode::Codigo;
use crate::erros::Falha;
use crate::valores::{Iterador, Valor};
use crate::vm::Vm;
use std::cell::{Cell, RefCell};

/// O que o código compilado devolve.
pub const SAIU: u32 = 0;
pub const ERRO: u32 = 1;
pub const NAO_ENTROU: u32 = 2;
/// `retorne`: o valor está em `ctx.tmp`; o quadro ainda está lá (quem chamou o desempilha).
pub const RETORNOU: u32 = 3;

/// Contexto passado ao código compilado (e dele para as funções de apoio). O layout é usado
/// pelo código gerado: não mudar a ordem sem mudar `gerar.rs`.
#[repr(C)]
pub struct Ctx {
    /// Endereço da variável local 0 do quadro (muda se a pilha da VM for realocada).
    pub quadro: *mut Valor,
    pub vm: *mut Vm,
    pub code: *const Codigo,
    pub base: usize,
    pub fi: usize,
    pub nlocais: usize,
    /// Na saída: instrução (em u32) onde o interpretador continua e altura da pilha de operandos.
    pub pc: u64,
    pub altura: u64,
    /// Resultado das funções de apoio (um ou dois valores).
    pub tmp: [u64; 4],
    /// Valor entregue a uma função de apoio que pode ficar com ele.
    pub arg: [u64; 2],
    /// Ligação do quadro às globais (o código compilado lê as globais direto quando é a mesma
    /// da compilação).
    pub lig: *const crate::bytecode::Ligacao,
    /// Na saída (SAIU/ERRO): ajustes que o código deixou para o Rust fazer nas posições da pilha
    /// (ver `aplicar_ajustes`); nulo se não há.
    pub ajuste: *const u32,
    /// Na saída: campos das faixas (atual, fim, passo, acabou) que viram caixas de iterador.
    pub faixas: [u64; 4 * MAX_FAIXAS_SAIDA],
}

/// Faixas de `para` que uma saída entrega em `ctx.faixas` (com mais, cria as caixas na hora).
pub const MAX_FAIXAS_SAIDA: usize = 4;

pub const OFF_QUADRO: i32 = 0;
pub const OFF_PC: i32 = 48;
pub const OFF_ALTURA: i32 = 56;
pub const OFF_TMP: i32 = 64;
pub const OFF_ARG: i32 = 96;
pub const OFF_LIG: i32 = 112;
pub const OFF_AJUSTE: i32 = 120;
pub const OFF_FAIXAS: i32 = 128;
pub const OFF_VM: i32 = 8;
pub const OFF_CODE: i32 = 16;
pub const OFF_BASE: i32 = 24;
pub const OFF_FI: i32 = 32;
pub const OFF_NLOCAIS: i32 = 40;
/// Onde fica o valor dentro do bloco de um `Rc` (depois das duas contagens).
pub const OFF_RC_VALOR: i32 = 16;

type FuncaoJit = unsafe extern "C" fn(*mut Ctx, u32) -> u32;

pub struct Compilado {
    func: FuncaoJit,
    _mem: memoria::Bloco,
    /// Por instrução: identificação da entrada (u16::MAX: não é entrada).
    entradas: Box<[u16]>,
    nlocais: usize,
    /// Entradas recusadas (tipos diferentes dos compilados).
    recusas: Cell<u32>,
    // Para a chamada direta entre funções compiladas (lidos pelo código gerado):
    nparams: usize,
    extras: usize,
    /// Espaço que a pilha precisa ter livre ao entrar (ver `bytecode::Entrada`).
    espaco: usize,
    tipado: u64,
    /// Tipos vistos e contadores (gravados pelo código gerado).
    perfil: Box<Perfil>,
    /// Funções embutidas no código (comparadas pelo endereço: precisam continuar vivas).
    _vivos: Vec<Valor>,
    /// Listas de ajustes das saídas (o código aponta para elas).
    _ajustes: Vec<Box<[u32]>>,
}

/// O que o código compilado anota para a próxima compilação. Camada 1 (a primeira): anota os
/// tipos que passam em cada leitura de lista, campo, chamada e global, e conta voltas de laço e
/// entradas; no limite, pede a recompilação. Camada 2: supõe o tipo onde só um apareceu (e
/// confere); cada suposição que falha volta ao interpretador, anota o tipo novo e, depois de
/// algumas, pede outra recompilação.
#[repr(C)]
pub struct Perfil {
    pub voltas: Cell<u64>,
    pub falhas: Cell<u64>,
    pub recompilar: Cell<u64>,
    /// Por instrução: bits dos tipos vistos (0 nulo, 1 booleano, 2 inteiro, 3 decimal, 4 outro).
    pub tipos: Box<[u8]>,
}

pub const PERFIL_VOLTAS: i32 = 0;
pub const PERFIL_FALHAS: i32 = 8;
pub const PERFIL_RECOMPILAR: i32 = 16;
/// Suposições que falham antes de pedir outra compilação.
pub const MAX_FALHAS: i64 = 16;

/// Voltas de laço (ou entradas) da janela em que o interpretador anota os tipos.
pub fn limite_camada2() -> i64 {
    if limiar() <= 1 {
        2
    } else {
        1000
    }
}

/// Estado do JIT guardado em cada `Codigo`.
pub struct EstadoJit {
    compilado: Cell<*const Compilado>,
    dono: RefCell<Option<Box<Compilado>>>,
    /// Contagem regressiva até compilar (voltas de laço + chamadas).
    conta: Cell<i32>,
    tentativas: Cell<u8>,
    /// Começo da janela cronometrada (ns desde o início do processo; 0: ainda aquecendo).
    janela: Cell<u64>,
    /// Janelas em que cada volta levou muito tempo (o trabalho está na biblioteca).
    lentas: Cell<u8>,
    /// Tempo por volta no interpretador (ns), medido antes da primeira compilação.
    ns_interpretado: Cell<u64>,
    /// Janela antes da primeira compilação em que o interpretador anota os tipos vistos em cada
    /// instrução (bits como em `Perfil::tipos`); `coleta_ptr` aponta para eles (nulo fora da
    /// janela) e `restantes` conta as voltas (ou chamadas) que faltam.
    coleta: RefCell<Option<Box<[u8]>>>,
    coleta_ptr: Cell<*mut u8>,
    restantes: Cell<i32>,
    /// `TEMPO_FORA` quando a janela começou.
    fora_inicio: Cell<u64>,
}

/// Voltas (ou chamadas) antes de começar a cronometrar.
const AQUECIMENTO: i32 = 64;
/// Acima disto por volta (ns), o trabalho de cada volta está nas funções da biblioteca (mapas,
/// textos, inteiros grandes...): o código compilado ganharia pouco e a compilação custa
/// milissegundos.
const VOLTA_LENTA_NS: u64 = 1000;

fn agora_ns() -> u64 {
    thread_local! {
        static INICIO: std::time::Instant = std::time::Instant::now();
    }
    INICIO.with(|i| i.elapsed().as_nanos() as u64).max(1)
}

/// `GALO_JIT=sempre` e limites dados à mão: compila sem cronometrar.
fn cronometrar() -> bool {
    limiar() == LIMIAR_PADRAO
}

impl Default for EstadoJit {
    fn default() -> EstadoJit {
        EstadoJit {
            compilado: Cell::new(std::ptr::null()),
            dono: RefCell::new(None),
            conta: Cell::new(if cronometrar() { AQUECIMENTO } else { limiar() }),
            tentativas: Cell::new(0),
            janela: Cell::new(0),
            lentas: Cell::new(0),
            ns_interpretado: Cell::new(0),
            coleta: RefCell::new(None),
            coleta_ptr: Cell::new(std::ptr::null_mut()),
            restantes: Cell::new(0),
            fora_inicio: Cell::new(0),
        }
    }
}

impl EstadoJit {
    /// Já compilado, ou passou do limite agora: vale chamar `aquecer`.
    #[inline(always)]
    pub fn quente(&self) -> bool {
        if !self.compilado.get().is_null() {
            return true;
        }
        let c = self.conta.get() - 1;
        self.conta.set(c);
        c <= 0
    }

    #[inline(always)]
    pub fn compilado(&self) -> bool {
        !self.compilado.get().is_null()
    }

    /// Onde o interpretador anota os tipos desta função (nulo: fora da janela de anotação).
    #[inline(always)]
    pub fn coleta(&self) -> *mut u8 {
        self.coleta_ptr.get()
    }
}

thread_local! {
    static DESCARTADOS: RefCell<Vec<Box<Compilado>>> = const { RefCell::new(Vec::new()) };
    /// Tempo (ns) gasto fora do interpretador enquanto há janelas de anotação abertas (no código
    /// compilado e compilando): não conta como tempo das voltas da janela.
    static TEMPO_FORA: Cell<u64> = const { Cell::new(0) };
    static JANELAS: Cell<u32> = const { Cell::new(0) };
    static MEDINDO: Cell<bool> = const { Cell::new(false) };
}

/// Máximo de compilações de uma mesma função (os tipos mudaram e a entrada passou a ser recusada).
const MAX_TENTATIVAS: u8 = 6;
/// Entradas recusadas antes de recompilar com os tipos de agora.
const MAX_RECUSAS: u32 = 64;

fn limiar() -> i32 {
    thread_local! {
        static L: i32 = {
            let ativo = cfg!(any(target_arch = "x86_64", all(target_os = "macos", target_arch = "aarch64")));
            relatorio::iniciar();
            match std::env::var("GALO_JIT").ok().as_deref() {
                _ if !ativo => i32::MAX,
                Some("0") | Some("nao") | Some("não") => i32::MAX,
                Some("sempre") => 1,
                Some(n) => n.parse::<i32>().ok().filter(|n| *n > 0).unwrap_or(LIMIAR_PADRAO),
                None => LIMIAR_PADRAO,
            }
        };
    }
    L.with(|l| *l)
}

const LIMIAR_PADRAO: i32 = 1000;

/// Contadores para `GALO_JIT_RELATORIO=1` (impressos na saída de erros quando a thread da VM
/// termina): compilações, compilações recusadas, entradas, entradas recusadas, saídas, erros.
pub mod relatorio {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};
    static ATIVO: AtomicBool = AtomicBool::new(false);
    pub fn iniciar() {
        if std::env::var("GALO_JIT_RELATORIO").map_or(false, |v| !v.is_empty() && v != "0") {
            ATIVO.store(true, Ordering::Relaxed);
        }
    }
    pub const COMPILOU: usize = 0;
    pub const RECUSOU: usize = 1;
    pub const ENTROU: usize = 2;
    pub const NAO_ENTROU: usize = 3;
    pub const SAIU: usize = 4;
    pub const ERRO: usize = 5;
    const NOMES: [&str; 6] = ["compiladas", "recusadas", "entradas", "entradas recusadas", "saídas", "erros"];

    pub struct Contadores {
        pub ativo: bool,
        pub c: [Cell<u64>; 6],
    }
    impl Drop for Contadores {
        fn drop(&mut self) {
            if self.ativo {
                let partes: Vec<String> = (0..6).map(|i| format!("{} {}", self.c[i].get(), NOMES[i])).collect();
                eprintln!("jit: {}", partes.join(", "));
            }
        }
    }
    thread_local! {
        pub static C: Contadores = Contadores {
            ativo: std::env::var("GALO_JIT_RELATORIO").map_or(false, |v| !v.is_empty() && v != "0"),
            c: Default::default(),
        };
    }
    #[inline(always)]
    pub fn contar(i: usize) {
        if ATIVO.load(Ordering::Relaxed) {
            let _ = C.try_with(|c| c.c[i].set(c.c[i].get() + 1));
        }
    }
    pub fn detalhar() -> bool {
        std::env::var("GALO_JIT_RELATORIO").map_or(false, |v| v == "2" || v == "3")
    }
    /// `GALO_JIT_RELATORIO=3`: também cada saída do código compilado (função e instrução).
    pub fn saidas() -> bool {
        thread_local! {
            static S: bool = std::env::var("GALO_JIT_RELATORIO").map_or(false, |v| v == "3");
        }
        S.with(|s| *s)
    }
}

pub enum Resultado {
    /// Nada mudou: o interpretador continua.
    NaoEntrou,
    /// Rodou e devolveu o quadro ao interpretador (pc e pilha atualizados).
    Saiu,
    Erro(Falha),
    /// A função terminou com este valor (o quadro ainda precisa ser desempilhado).
    Retornou(Valor),
    /// Começou (ou continua) a janela em que o interpretador anota os tipos desta função: o
    /// quadro segue no modo que anota (`Vm::rodar::<true>`).
    Perfilar,
}

/// Chamado pelo interpretador quando `EstadoJit::quente()`. Na primeira vez, abre a janela em que
/// o interpretador anota os tipos (`Perfilar`); no fim dela, compila com o que foi visto (se
/// valer) e entra no código compilado na instrução `pc` do quadro `fi` (com a pilha sincronizada).
#[inline(never)]
pub fn aquecer(vm: &mut Vm, fi: usize, pc: usize) -> Resultado {
    // SAFETY: o quadro guarda o Rc<Closure> que guarda o código; nem a compilação nem o código
    // compilado removem o quadro.
    let code: &Codigo = unsafe { &*(&*vm.frames[fi].func.code as *const Codigo) };
    let est = &code.jit;
    let mut tipos_vistos: Option<Box<[u8]>> = None;
    let atual = est.compilado.get();
    if !atual.is_null() {
        let c = unsafe { &*atual };
        let p = &c.perfil;
        if p.recompilar.get() != 0 {
            // suposições que falharam: compila de novo, com os tipos vistos desde então
            if est.tentativas.get() < MAX_TENTATIVAS {
                tipos_vistos = Some(p.tipos.clone());
                descartar(code);
            } else {
                p.recompilar.set(0);
            }
        }
    }
    if est.compilado.get().is_null() {
        if est.tentativas.get() >= MAX_TENTATIVAS {
            est.conta.set(i32::MAX);
            return Resultado::NaoEntrou;
        }
        if tipos_vistos.is_none() {
            match janela_de_tipos(code, est) {
                Some(t) => tipos_vistos = Some(t),
                None if est.coleta_ptr.get().is_null() => return Resultado::NaoEntrou,
                None => return Resultado::Perfilar,
            }
        }
        est.tentativas.set(est.tentativas.get() + 1);
        let inicio = std::time::Instant::now();
        let r = compilar(vm, fi, pc, tipos_vistos);
        let gasto = inicio.elapsed().as_nanos() as u64;
        TEMPO_FORA.with(|t| t.set(t.get() + gasto));
        relatorio::contar(if r.is_some() { relatorio::COMPILOU } else { relatorio::RECUSOU });
        if relatorio::detalhar() {
            eprintln!(
                "jit: {} '{}' (instrução {}, {:.2} ms)",
                if r.is_some() { "compilou" } else { "recusou" },
                code.name,
                pc / 2,
                inicio.elapsed().as_secs_f64() * 1000.0
            );
        }
        match r {
            Some(c) => {
                est.compilado.set(&*c as *const Compilado);
                *est.dono.borrow_mut() = Some(c);
            }
            None => {
                est.conta.set(i32::MAX);
                return Resultado::NaoEntrou;
            }
        }
    }
    entrar(vm, fi, pc)
}

/// Antes da primeira compilação: uma janela de voltas (ou chamadas) em que o interpretador anota
/// os tipos que passam pelas leituras (ver `Vm::rodar::<true>`), cronometrada. Cada volta da
/// janela passa por aqui (`conta` fica em 1). No fim, devolve os tipos se vale compilar; `None`
/// com a janela aberta (o interpretador segue anotando) ou, fechada, se não vale.
fn janela_de_tipos(code: &Codigo, est: &EstadoJit) -> Option<Box<[u8]>> {
    let tamanho = limite_camada2() as i32;
    if est.coleta_ptr.get().is_null() {
        let mut t = vec![0u8; code.code.len() / 2].into_boxed_slice();
        est.coleta_ptr.set(t.as_mut_ptr());
        *est.coleta.borrow_mut() = Some(t);
        est.restantes.set(tamanho);
        est.janela.set(agora_ns());
        est.fora_inicio.set(TEMPO_FORA.with(|t| t.get()));
        JANELAS.with(|j| j.set(j.get() + 1));
        est.conta.set(1);
        return None;
    }
    let r = est.restantes.get() - 1;
    if r > 0 {
        est.restantes.set(r);
        est.conta.set(1);
        return None;
    }
    est.coleta_ptr.set(std::ptr::null_mut());
    JANELAS.with(|j| j.set(j.get().saturating_sub(1)));
    let tipos = est.coleta.borrow_mut().take()?;
    if cronometrar() {
        // muito tempo por volta: o trabalho está nas funções da biblioteca (mapas, textos,
        // inteiros grandes...); tenta de novo mais tarde, com janelas cada vez maiores (o
        // programa pode mudar de fase), e depois de algumas desiste
        let fora = TEMPO_FORA.with(|t| t.get()) - est.fora_inicio.get();
        let por_volta = agora_ns().saturating_sub(est.janela.get()).saturating_sub(fora) / tamanho as u64;
        est.ns_interpretado.set(por_volta);
        if por_volta > VOLTA_LENTA_NS {
            let n = est.lentas.get() + 1;
            est.lentas.set(n);
            est.conta.set(if n >= 4 { i32::MAX } else { AQUECIMENTO + LIMIAR_PADRAO * 8i32.pow(n as u32) });
            if relatorio::detalhar() {
                eprintln!("jit: não compilou '{}': {} ns por volta", code.name, por_volta);
            }
            return None;
        }
        // acessos a listas e mapas que precisam da função de apoio (mapas, por exemplo): se
        // forem a maioria, o código compilado quase não ganha do interpretador
        let (mut acessos, mut lentos) = (0, 0);
        for (k, &bits) in tipos.iter().enumerate() {
            let o = code.code[2 * k];
            if o == crate::bytecode::op::INDEX || o == crate::bytecode::op::STORE_INDEX {
                if bits != 0 {
                    acessos += 1;
                }
                if bits & 32 != 0 {
                    lentos += 1;
                }
            }
        }
        if acessos > 0 && lentos * 2 > acessos {
            if relatorio::detalhar() {
                eprintln!("jit: não compilou '{}': {} de {} acessos pela biblioteca", code.name, lentos, acessos);
            }
            est.conta.set(i32::MAX);
            return None;
        }
    }
    Some(tipos)
}

/// Entra no código compilado do quadro `fi` na instrução `pc` (em u32), se for uma entrada.
#[inline(never)]
pub fn entrar(vm: &mut Vm, fi: usize, pc: usize) -> Resultado {
    let q = &vm.frames[fi];
    let code: *const Codigo = &*q.func.code;
    let base = q.base;
    // SAFETY: o quadro guarda o Rc<Closure> que guarda o código; o código compilado não remove
    // o quadro.
    let codigo = unsafe { &*code };
    let c = codigo.jit.compilado.get();
    if c.is_null() {
        return Resultado::NaoEntrou;
    }
    let c = unsafe { &*c };
    let e = match c.entradas.get(pc / 2) {
        Some(&e) if e != u16::MAX => e,
        _ => return Resultado::NaoEntrou,
    };
    executar_em(vm, c, codigo, fi, base, e)
}

/// Começo da função compilada do quadro `fi` (recém-empilhado), se existir (e se ela não pediu
/// outra compilação: aí a chamada passa pelo interpretador, que recompila).
#[inline]
pub fn entrada_inicial(codigo: &Codigo) -> Option<(&Compilado, u16)> {
    let c = codigo.jit.compilado.get();
    if c.is_null() {
        return None;
    }
    let c = unsafe { &*c };
    if c.perfil.recompilar.get() != 0 {
        return None;
    }
    match c.entradas.first() {
        Some(&e) if e != u16::MAX => Some((c, e)),
        _ => None,
    }
}

pub fn executar_em(vm: &mut Vm, c: &Compilado, codigo: &Codigo, fi: usize, base: usize, e: u16) -> Resultado {
    let code = codigo as *const Codigo;
    let mut ctx = Ctx {
        quadro: unsafe { vm.pilha.as_mut_ptr().add(base) },
        vm: vm as *mut Vm,
        code,
        base,
        fi,
        nlocais: c.nlocais,
        pc: 0,
        altura: 0,
        tmp: [0; 4],
        arg: [0; 2],
        lig: &*vm.frames[fi].func.lig,
        ajuste: std::ptr::null(),
        faixas: [0; 4 * MAX_FAIXAS_SAIDA],
    };
    // com janelas de anotação abertas, o tempo aqui não é do interpretador (ver TEMPO_FORA)
    let medir = JANELAS.with(|j| j.get()) > 0 && !MEDINDO.with(|m| m.get());
    let t0 = if medir {
        MEDINDO.with(|m| m.set(true));
        agora_ns()
    } else {
        0
    };
    let st = unsafe { (c.func)(&mut ctx, e as u32) };
    if medir {
        let d = agora_ns() - t0;
        TEMPO_FORA.with(|t| t.set(t.get() + d));
        MEDINDO.with(|m| m.set(false));
    }
    relatorio::contar(match st {
        SAIU | RETORNOU => relatorio::SAIU,
        ERRO => relatorio::ERRO,
        _ => relatorio::NAO_ENTROU,
    });
    if st != NAO_ENTROU {
        relatorio::contar(relatorio::ENTROU);
        if (st == SAIU || st == RETORNOU) && relatorio::saidas() {
            eprintln!("jit: {} de '{}' na instrução {}", if st == SAIU { "saiu" } else { "retornou" }, codigo.name, ctx.pc / 2);
        }
    }
    match st {
        RETORNOU => {
            unsafe { vm.pilha.set_len(base + c.nlocais) };
            // o desempilhar do interpretador libera o que está no começo do quadro: num quadro de
            // função é o lugar dela (nulo); no programa principal sem variáveis, é a pilha de
            // operandos, que o código compilado pode ter usado
            let inicio = vm.frames[fi].inicio;
            if inicio >= base + c.nlocais {
                unsafe { std::ptr::write(vm.pilha.as_mut_ptr().add(inicio), Valor::Nulo) };
            }
            let v = unsafe { std::ptr::read(ctx.tmp.as_ptr() as *const Valor) };
            Resultado::Retornou(v)
        }
        SAIU | ERRO => {
            unsafe { aplicar_ajustes(&mut ctx) };
            vm.frames[fi].pc = ctx.pc as usize;
            unsafe { vm.pilha.set_len(base + c.nlocais + ctx.altura as usize) };
            if st == SAIU {
                Resultado::Saiu
            } else {
                Resultado::Erro(vm.jit_erro.take().unwrap_or_else(|| Falha::Interna("erro sem descrição no código compilado".into())))
            }
        }
        _ => {
            registrar_recusa(codigo, c);
            Resultado::NaoEntrou
        }
    }
}

/// Completa uma saída do código compilado: as posições da pilha que ele deixou como empréstimo
/// ganham mais uma referência, e as faixas viram caixas de iterador. `ctx.ajuste` aponta para
/// `[n, posição, tipo, posição, tipo...]` (posição a partir da variável 0 do quadro; tipo 0:
/// empréstimo; tipo j + 1: a faixa `j` de `ctx.faixas`).
pub unsafe fn aplicar_ajustes(ctx: &mut Ctx) {
    let a = ctx.ajuste;
    if a.is_null() {
        return;
    }
    ctx.ajuste = std::ptr::null();
    let n = *a as usize;
    for i in 0..n {
        let pos = *a.add(1 + 2 * i) as usize;
        let tipo = *a.add(2 + 2 * i) as usize;
        let lugar = ctx.quadro.add(pos);
        if tipo == 0 {
            std::mem::forget((*lugar).clone());
        } else {
            let f = &ctx.faixas[4 * (tipo - 1)..4 * tipo];
            let caixa = Box::new(Iterador::Faixa { atual: f[0] as i64, fim: f[1] as i64, passo: f[2] as i64, acabou: f[3] & 1 != 0 });
            let w: [u64; 2] = [etiqueta::ITER as u64, Box::into_raw(caixa) as u64];
            std::ptr::write(lugar as *mut [u64; 2], w);
        }
    }
}

/// O código compilado recusou a entrada (tipos diferentes). Depois de muitas recusas, os tipos
/// mudaram: descarta o código (a próxima vez que esquentar, compila de novo com os tipos de
/// agora). Ele pode estar em uso mais abaixo na pilha (recursão): a memória só é liberada no fim
/// da thread.
pub fn registrar_recusa(codigo: &Codigo, c: &Compilado) {
    let r = c.recusas.get() + 1;
    c.recusas.set(r);
    if r >= MAX_RECUSAS && std::ptr::eq(codigo.jit.compilado.get(), c) {
        descartar(codigo);
        codigo.jit.conta.set(if cronometrar() { AQUECIMENTO } else { limiar() });
        codigo.jit.janela.set(0);
    }
}

/// Tira o código compilado de uso. Ele pode estar em execução mais abaixo na pilha (recursão):
/// a memória só é liberada no fim da thread.
fn descartar(codigo: &Codigo) {
    codigo.jit.compilado.set(std::ptr::null());
    if let Some(velho) = codigo.jit.dono.borrow_mut().take() {
        DESCARTADOS.with(|d| d.borrow_mut().push(velho));
    }
}

/// Onde ficam as partes de uma lista e de um registro (em bytes, a partir do valor dentro do
/// bloco do `Rc`), descobertas na execução com valores de verdade (o `RefCell` não tem layout
/// garantido). Com `None`, o código compilado usa as funções de apoio.
#[derive(Clone, Copy)]
pub struct LayoutObjetos {
    pub vec: LayoutVec,
    /// Lista: indicador de empréstimo do RefCell, começo do `Itens`, o `Rastro`.
    pub lista_flag: i32,
    pub lista_itens: i32,
    pub lista_gc: i32,
    /// Registro: o tipo (Rc), indicador de empréstimo e o vetor de valores.
    pub reg_tipo: i32,
    pub reg_flag: i32,
    pub reg_vec: i32,
}

pub fn layout_objetos() -> Option<LayoutObjetos> {
    use crate::valores::{Itens, Lista, Registro, Vetor};
    use std::cell::RefCell;
    use std::mem::{offset_of, size_of};
    /// Posição do indicador de empréstimo: a única palavra que vai de 0 a 1 com um `borrow()`.
    fn flag<T>(c: &RefCell<T>) -> Option<usize> {
        let n = size_of::<RefCell<T>>() / 8;
        let p = c as *const RefCell<T> as *const u64;
        let antes: Vec<u64> = (0..n).map(|i| unsafe { *p.add(i) }).collect();
        let g = c.borrow();
        let durante: Vec<u64> = (0..n).map(|i| unsafe { *p.add(i) }).collect();
        drop(g);
        let mudou: Vec<usize> = (0..n).filter(|&i| antes[i] != durante[i]).collect();
        match mudou.as_slice() {
            [i] if antes[*i] == 0 && durante[*i] == 1 => Some(*i * 8),
            _ => None,
        }
    }
    thread_local! {
        static L: Option<LayoutObjetos> = (|| {
            let vec = layout_vec()?;
            // lista: RefCell<Itens> no começo (repr(C)); dentro dele, o indicador e o Itens
            let lv = Valor::lista(vec![Valor::Int(11), Valor::Int(22), Valor::Int(33)]);
            let l: &Lista = match &lv {
                Valor::Lista(l) => l,
                _ => return None,
            };
            if offset_of!(Lista, itens) != 0 || size_of::<RefCell<Itens>>() != size_of::<Itens>() + 8 {
                return None;
            }
            let lf = flag(&l.itens)?;
            let li = if lf == 0 { 8 } else { 0 };
            let base = l as *const Lista as *const u8;
            unsafe {
                let it = base.add(li);
                // Itens::Valores(vec) (lido como Vetor): o tipo e o Vec 8 bytes depois
                let ptr = *(it.add(8 + vec.ptr as usize) as *const usize);
                let len = *(it.add(8 + vec.len as usize) as *const usize);
                let dados = match &**l.itens.borrow() {
                    Vetor::Valores(v) => v.as_ptr() as usize,
                    _ => return None,
                };
                if *(it as *const u64) != 0 || ptr != dados || len != 3 {
                    return None;
                }
                // compartilhado (durante um `para cada`): tipo 4 e o Rc<Vetor> no lugar do Vec
                let snap = l.itens.borrow_mut().instantaneo();
                let rcp = *(it.add(8) as *const usize);
                let vptr = *((rcp + 24 + vec.ptr as usize) as *const usize);
                let dados = match &*snap {
                    Vetor::Valores(v) => v.as_ptr() as usize,
                    _ => return None,
                };
                if *(it as *const u64) != 4 || *((rcp + 16) as *const u64) != 0 || vptr != dados {
                    return None;
                }
            }
            // listas compactas: o tipo do Vetor e o Vec com os itens soltos
            for (v, tipo, tam) in [
                (Vetor::Inteiros(vec![7, 8, 9]), 1u64, 8usize),
                (Vetor::Decimais(vec![7.5, 8.5, 9.5]), 2, 8),
                (Vetor::Booleanos(vec![true, false, true]), 3, 1),
            ] {
                let esperado: [u8; 3] = match &v {
                    Vetor::Inteiros(_) => [7, 8, 9],
                    Vetor::Decimais(_) => [0, 0, 0],
                    _ => [1, 0, 1],
                };
                let lv = Valor::lista_de(v);
                let l: &Lista = match &lv {
                    Valor::Lista(l) => l,
                    _ => return None,
                };
                let base = l as *const Lista as *const u8;
                unsafe {
                    let it = base.add(li);
                    let ptr = *(it.add(8 + vec.ptr as usize) as *const *const u8);
                    let len = *(it.add(8 + vec.len as usize) as *const usize);
                    if *(it as *const u64) != tipo || len != 3 {
                        return None;
                    }
                    match tipo {
                        2 => {
                            if *(ptr as *const f64).add(2) != 9.5 {
                                return None;
                            }
                        }
                        _ => {
                            for (i, &e) in esperado.iter().enumerate() {
                                if *ptr.add(i * tam) != e {
                                    return None;
                                }
                            }
                        }
                    }
                }
            }
            // registro
            let reg_tipo = offset_of!(Registro, tipo);
            let off_val = offset_of!(Registro, valores);
            if size_of::<RefCell<Vec<Valor>>>() != 32 {
                return None;
            }
            let c: RefCell<Vec<Valor>> = RefCell::new(vec![Valor::Int(5), Valor::Int(6)]);
            let rf = flag(&c)?;
            let rv = if rf == 0 { 8 } else { 0 };
            unsafe {
                let b = &c as *const RefCell<Vec<Valor>> as *const u8;
                let ptr = *(b.add(rv + vec.ptr as usize) as *const usize);
                let len = *(b.add(rv + vec.len as usize) as *const usize);
                if ptr != c.borrow().as_ptr() as usize || len != 2 {
                    return None;
                }
            }
            Some(LayoutObjetos {
                vec,
                lista_flag: lf as i32,
                lista_itens: li as i32,
                lista_gc: offset_of!(Lista, gc) as i32,
                reg_tipo: reg_tipo as i32,
                reg_flag: (off_val + rf) as i32,
                reg_vec: (off_val + rv) as i32,
            })
        })();
    }
    L.with(|l| *l)
}

/// Posições (em bytes) do ponteiro, da capacidade e do tamanho dentro de um `Vec` (o Rust não
/// garante a ordem; é descoberta na execução e conferida em três tipos de vetor).
#[derive(Clone, Copy)]
pub struct LayoutVec {
    pub ptr: i32,
    pub cap: i32,
    pub len: i32,
}

pub fn layout_vec() -> Option<LayoutVec> {
    fn achar<T>(v: &Vec<T>) -> Option<(usize, usize, usize)> {
        if std::mem::size_of::<Vec<T>>() != 24 {
            return None;
        }
        let w: [usize; 3] = unsafe { std::mem::transmute_copy(v) };
        let i = |x: usize| w.iter().position(|&y| y == x);
        let (p, c, l) = (i(v.as_ptr() as usize)?, i(v.capacity())?, i(v.len())?);
        if p == c || p == l || c == l {
            return None;
        }
        Some((p, c, l))
    }
    thread_local! {
        static L: Option<LayoutVec> = {
            let mut a: Vec<u64> = Vec::with_capacity(7);
            a.extend([1, 2, 3]);
            let mut b: Vec<Valor> = Vec::with_capacity(9);
            b.push(Valor::Nulo);
            b.push(Valor::Int(1));
            let mut c: Vec<[u64; 4]> = Vec::with_capacity(5);
            c.push([0; 4]);
            match (achar(&a), achar(&b), achar(&c)) {
                (Some(x), Some(y), Some(z)) if x == y && y == z => {
                    Some(LayoutVec { ptr: 8 * x.0 as i32, cap: 8 * x.1 as i32, len: 8 * x.2 as i32 })
                }
                _ => None,
            }
        };
    }
    L.with(|l| *l)
}

fn compilar(vm: &Vm, fi: usize, pc: usize, tipos_vistos: Option<Box<[u8]>>) -> Option<Box<Compilado>> {
    if !layout_confere() {
        return None;
    }
    let q = &vm.frames[fi];
    let code: &Codigo = &q.func.code;
    let base = q.base;
    let nlocais = code.nlocals;
    let tipo = |i: usize| vm.pilha.get(i).map(analise::T::de_valor).unwrap_or(analise::T::Val);
    let nparams = code.params.len().min(nlocais);
    let params: Vec<analise::T> = (0..nparams).map(|i| tipo(base + i)).collect();
    let osr = if pc != 0 {
        let topo = vm.pilha.len();
        let locais: Vec<analise::T> = (0..nlocais).map(|i| tipo(base + i)).collect();
        let pilha: Vec<analise::T> = (base + nlocais..topo).map(tipo).collect();
        let triv = locais.iter().map(|t| t.registrador()).collect();
        Some((pc / 2, analise::Estado { locais, pilha, triv }))
    } else {
        None
    };
    let n = code.code.len() / 2;
    // (a camada 1, que anota tipos, fica para quando não há tipos vistos)
    let camada = if tipos_vistos.is_some() { 2 } else { 1 };
    let perfil = Box::new(Perfil {
        voltas: Cell::new(0),
        falhas: Cell::new(0),
        recompilar: Cell::new(0),
        tipos: tipos_vistos.filter(|t| t.len() == n).unwrap_or_else(|| vec![0u8; n].into_boxed_slice()),
    });
    // LOAD_GLOBAL de `raiz` que o gerador troca pela instrução do processador
    let lig = &q.func.lig;
    let raiz_global: Vec<bool> = (0..n)
        .map(|k| {
            code.code[2 * k] == crate::bytecode::op::LOAD_GLOBAL
                && gerar::global_e_raiz(lig, code.code[2 * k + 1] as usize)
        })
        .collect();
    let an = analise::Analise::nova(code, &params, osr, if camada == 2 { Some(&perfil.tipos) } else { None }, &raiz_global)?;
    let (bytes, vivos, ajustes) = gerar::gerar(code, &an, &q.func.lig, &perfil, camada)?;
    let mem = memoria::Bloco::com_codigo(&bytes)?;
    // GALO_JIT_DUMP=<pasta>: grava o código de máquina (para desmontar com objdump)
    if let Ok(pasta) = std::env::var("GALO_JIT_DUMP") {
        let nome = format!("{}/{}-c{}-{:x}.bin", pasta, code.name, camada, mem.ptr() as usize);
        let _ = std::fs::write(nome, &bytes);
    }
    let mut entradas = vec![u16::MAX; an.n].into_boxed_slice();
    for (i, &k) in an.entradas.iter().enumerate() {
        if i < u16::MAX as usize && an.estado[k].is_some() {
            entradas[k] = i as u16;
        }
    }
    let func: FuncaoJit = unsafe { std::mem::transmute(mem.ptr()) };
    let e = code.entrada();
    Some(Box::new(Compilado {
        func,
        _mem: mem,
        entradas,
        nlocais,
        recusas: Cell::new(0),
        nparams: e.nparams,
        extras: e.extras,
        espaco: e.espaco?,
        tipado: e.typed as u64,
        perfil,
        _vivos: vivos,
        _ajustes: ajustes,
    }))
}

/// Confere, uma vez, o layout de `Valor` e `Iterador` que o código gerado supõe.
fn layout_confere() -> bool {
    thread_local! {
        static OK: bool = {
            fn palavras(v: &Valor) -> [u64; 2] {
                unsafe { std::mem::transmute_copy(v) }
            }
            let mut ok = std::mem::size_of::<Valor>() == 16;
            ok &= palavras(&Valor::Int(-5)) == [2, (-5i64) as u64];
            ok &= palavras(&Valor::Dec(1.5)) == [3, 1.5f64.to_bits()];
            ok &= palavras(&Valor::Nulo)[0] == 0;
            ok &= palavras(&Valor::SemValor)[0] == 4;
            let b = palavras(&Valor::Bool(true));
            ok &= b[0] == 1 && (b[1] & 0xff) == 1;
            let it = Valor::Iter(Box::new(Iterador::Faixa { atual: 11, fim: 22, passo: 33, acabou: true }));
            let w = palavras(&it);
            ok &= w[0] == 17;
            if ok {
                let p = w[1] as *const u64;
                unsafe {
                    ok &= *p == 0 && *p.add(1) == 11 && *p.add(2) == 22 && *p.add(3) == 33 && (*p.add(4) & 0xff) == 1;
                }
            }
            ok &= std::mem::offset_of!(Ctx, quadro) == OFF_QUADRO as usize
                && std::mem::offset_of!(Ctx, pc) == OFF_PC as usize
                && std::mem::offset_of!(Ctx, altura) == OFF_ALTURA as usize
                && std::mem::offset_of!(Ctx, tmp) == OFF_TMP as usize
                && std::mem::offset_of!(Ctx, arg) == OFF_ARG as usize
                && std::mem::offset_of!(Ctx, lig) == OFF_LIG as usize;
            ok &= std::mem::offset_of!(Ctx, vm) == OFF_VM as usize
                && std::mem::offset_of!(Ctx, code) == OFF_CODE as usize
                && std::mem::offset_of!(Ctx, base) == OFF_BASE as usize
                && std::mem::offset_of!(Ctx, fi) == OFF_FI as usize
                && std::mem::offset_of!(Ctx, nlocais) == OFF_NLOCAIS as usize;
            // o valor de um Rc fica 16 bytes depois do começo do bloco
            let rv = std::rc::Rc::new([0u64; 4]);
            let wv: usize = unsafe { std::mem::transmute_copy(&rv) };
            ok &= std::rc::Rc::as_ptr(&rv) as usize == wv + OFF_RC_VALOR as usize;
            // a contagem de referências do Rc fica no começo do bloco para onde ele aponta
            let r = std::rc::Rc::new(Valor::Int(7));
            let r2 = r.clone();
            let w: usize = unsafe { std::mem::transmute_copy(&r) };
            ok &= unsafe { *(w as *const usize) } == 2;
            drop(r2);
            ok &= unsafe { *(w as *const usize) } == 1;
            let t = Valor::texto("x");
            let wt = palavras(&t);
            if let Valor::Texto(rc) = &t {
                ok &= unsafe { *(wt[1] as *const usize) } == std::rc::Rc::strong_count(rc);
            }
            ok
        };
    }
    OK.with(|o| *o)
}

/// Tipos (etiquetas) de `Valor` usados pelo código gerado.
pub mod etiqueta {
    pub const NULO: i64 = 0;
    pub const BOOL: i64 = 1;
    pub const INT: i64 = 2;
    pub const DEC: i64 = 3;
    /// Maior etiqueta trivial (sem memória própria).
    pub const TRIVIAL: i64 = 4;
    pub const LISTA: i64 = 7;
    pub const FUNCAO: i64 = 9;
    pub const REGISTRO: i64 = 13;
    pub const NATIVA: i64 = 10;
    pub const ITER: i64 = 17;
}
