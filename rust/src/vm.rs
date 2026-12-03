//! Máquina virtual da GALO.
//!
//! Máquina de pilha com uma pilha explícita de quadros de chamada. Chamadas entre funções
//! GALO não usam a pilha do Rust: a recursão é limitada apenas por `max_frames` (padrão:
//! 100 000 chamadas aninhadas) e pela memória disponível.
//!
//! Variáveis locais e operandos ficam numa única pilha de valores: cada quadro guarda onde
//! começam as suas variáveis (`base`); os operandos vêm logo depois delas. O laço principal
//! troca de quadro (chamada e retorno) sem sair da função, como num interpretador em C.

use crate::bytecode::{op, Codigo, Const, Ligacao, ModuleEntry, Programa};
use crate::erros::{falha, falha_s, Falha, GaloErro, Res};
use crate::exata::Aleatorio;
use crate::nomes::{canonical, canonico};
use crate::ops::{self, Proximo};
use crate::valores::*;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

pub const DEFAULT_MAX_FRAMES: usize = 100_000;
/// Limite de chamadas aninhadas entre funções internas e funções GALO (mapear, ordenar...),
/// que usam a pilha do Rust.
const MAX_ANINHAMENTO_NATIVO: usize = 2_000;

pub struct Quadro {
    pub func: Rc<Closure>,
    pub pc: usize,
    pub base: usize,
    pub inicio: usize,
}

/// Bloco `tente` ativo: em que quadro está, para onde desviar e a altura da pilha a restaurar.
pub struct Tratador {
    pub quadro: usize,
    pub alvo: usize,
    pub altura: usize,
}

/// Para onde vai o que o programa mostra.
pub enum Saida {
    /// Saída padrão do processo.
    Padrao(Box<dyn Write>),
    /// Guardado na memória (testes, executar_programa).
    Memoria(Rc<RefCell<String>>),
}

/// De onde vem o que `leia` recebe.
pub enum Entrada {
    Padrao,
    /// Linhas fixas; o prompt é escrito na saída (como nos testes).
    Lista(std::collections::VecDeque<String>),
    Funcao(Box<dyn FnMut(&str) -> Option<String>>),
}

pub struct Vm {
    pub saida: Saida,
    pub entrada: Entrada,
    pub program_args: Vec<String>,
    pub max_frames: usize,
    pub globals: Rc<Globais>,
    pub builtins: Rc<Mapa_<String, Valor>>,
    pub frames: Vec<Quadro>,
    pub tratadores: Vec<Tratador>,
    pub pilha: Vec<Valor>,
    /// Vetores de argumentos reaproveitados nas chamadas de funções internas.
    args_livres: Vec<Vec<Valor>>,
    pub random: Aleatorio,
    pub module_table: Vec<Rc<ModuleEntry>>,
    pub loaded_modules: Mapa_<String, Rc<Modulo>>,
    pub base_dir: String,
    pub aninhamento: usize,
    /// Estado das bibliotecas (servidor web, bancos de dados...).
    pub extras: Mapa_<&'static str, Box<dyn std::any::Any>>,
}

fn vazio_cells() -> Rc<[Rc<Celula>]> {
    thread_local! {
        static VAZIO: Rc<[Rc<Celula>]> = Rc::from(Vec::new());
    }
    VAZIO.with(|v| v.clone())
}

/// Referência sem o tempo de vida do empréstimo: usada no laço principal para o código do
/// quadro atual, que continua vivo enquanto o quadro (que guarda o Rc) existir.
#[inline(always)]
unsafe fn solto<'a, T: ?Sized>(r: &T) -> &'a T {
    &*(r as *const T)
}

impl Vm {
    pub fn nova(saida: Saida, entrada: Entrada, args: Vec<String>, max_frames: usize) -> Vm {
        Vm {
            saida,
            entrada,
            program_args: args,
            max_frames,
            globals: Globais::novas(),
            builtins: crate::stdlib::builtins(),
            frames: Vec::new(),
            tratadores: Vec::new(),
            pilha: Vec::with_capacity(1024),
            args_livres: Vec::new(),
            random: Aleatorio::novo(),
            module_table: Vec::new(),
            loaded_modules: novo_hashmap(),
            base_dir: std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into()),
            aninhamento: 0,
            extras: novo_hashmap(),
        }
    }

    pub fn resolve_path(&self, path: &str) -> String {
        let p = std::path::Path::new(path);
        if p.is_absolute() {
            path.to_string()
        } else {
            std::path::Path::new(&self.base_dir).join(path).to_string_lossy().into_owned()
        }
    }

    // ------------------------------------------------------------ E/S

    pub fn write(&mut self, texto: &str) {
        match &mut self.saida {
            Saida::Padrao(w) => {
                let _ = w.write_all(texto.as_bytes());
            }
            Saida::Memoria(m) => m.borrow_mut().push_str(texto),
        }
    }

    pub fn flush(&mut self) {
        if let Saida::Padrao(w) = &mut self.saida {
            let _ = w.flush();
        }
    }

    pub fn read_line(&mut self, prompt: &str) -> Option<String> {
        self.flush();
        match &mut self.entrada {
            Entrada::Padrao => {
                if !prompt.is_empty() {
                    let mut o = std::io::stdout().lock();
                    let _ = o.write_all(prompt.as_bytes());
                    let _ = o.flush();
                }
                let mut bytes = Vec::new();
                use std::io::BufRead;
                match std::io::stdin().lock().read_until(b'\n', &mut bytes) {
                    Ok(0) => None,
                    Ok(_) => {
                        let mut linha = String::from_utf8_lossy(&bytes).into_owned();
                        if linha.ends_with('\n') {
                            linha.pop();
                            if cfg!(windows) && linha.ends_with('\r') {
                                linha.pop();
                            }
                        }
                        Some(linha)
                    }
                    Err(_) => None,
                }
            }
            Entrada::Lista(linhas) => {
                let l = linhas.pop_front();
                let p = prompt.to_string();
                self.write(&p);
                l
            }
            Entrada::Funcao(f) => f(prompt),
        }
    }

    // ------------------------------------------------------------ execução

    pub fn run(&mut self, programa: &Programa) -> Res<Valor> {
        self.module_table = programa
            .modules
            .iter()
            .map(|m| Rc::new(ModuleEntry { name: m.name.clone(), code: m.code.clone(), exports: m.exports.clone() }))
            .collect();
        let globais = self.globals.clone();
        let r = self.run_code(&programa.code, &globais);
        self.flush();
        r
    }

    fn quadro_de_modulo(&self, code: &Rc<Codigo>, globais: &Rc<Globais>, inicio: usize) -> Quadro {
        let lig = self.ligacao(code, globais);
        let func = Rc::new(Closure { code: code.clone(), cells: vazio_cells(), globals: globais.clone(), lig });
        Quadro { func, pc: 0, base: inicio, inicio }
    }

    fn run_code(&mut self, code: &Rc<Codigo>, globais: &Rc<Globais>) -> Res<Valor> {
        let stop = self.frames.len();
        let inicio = self.pilha.len();
        for _ in 0..code.nlocals {
            self.pilha.push(Valor::Nulo);
        }
        let q = self.quadro_de_modulo(code, globais, inicio);
        self.frames.push(q);
        let r = self.executar_protegido(stop);
        self.cortar_quadros(stop);
        self.pilha.truncate(inicio);
        r
    }

    /// Executa com proteção contra falhas internas (bytecode adulterado, por exemplo).
    fn executar_protegido(&mut self, stop: usize) -> Res<Valor> {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.executar(stop)));
        match r {
            Ok(v) => v,
            Err(p) => {
                let msg = if let Some(s) = p.downcast_ref::<&str>() {
                    s.to_string()
                } else if let Some(s) = p.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "pânico".into()
                };
                Err(Falha::Interna(format!("falha interna da máquina virtual: {}", msg)))
            }
        }
    }

    /// Liga um objeto de código às globais em que ele vai rodar (posições + funções internas).
    pub fn ligacao(&self, code: &Rc<Codigo>, globais: &Rc<Globais>) -> Rc<Ligacao> {
        if let Some(l) = code.ligacao.borrow().as_ref() {
            if Rc::ptr_eq(&l.globais, globais) {
                return l.clone();
            }
        }
        let keys = code.keys();
        let slots: Vec<usize> = keys.iter().map(|k| globais.slot(k)).collect();
        let internas: Vec<Option<Valor>> = keys.iter().map(|k| self.builtins.get(k).cloned()).collect();
        let l = Rc::new(Ligacao { globais: globais.clone(), slots, internas });
        *code.ligacao.borrow_mut() = Some(l.clone());
        l
    }

    /// Chama uma função GALO a partir de uma função interna (ex.: mapear, rotas do servidor).
    pub fn call_value(&mut self, f: &Valor, args: Vec<Valor>) -> Res<Valor> {
        self.call_value_kw(f, args, None)
    }

    pub fn call_value_kw(&mut self, f: &Valor, args: Vec<Valor>, kwargs: Option<Vec<(String, Valor)>>) -> Res<Valor> {
        match f {
            Valor::Nativa(n) => {
                if kwargs.as_ref().map_or(false, |k| !k.is_empty()) {
                    return Err(falha("G307", format!("A função interna '{}' não aceita argumentos nomeados.", n.name)));
                }
                check_native_arity(n, args.len())?;
                let fun = n.fun.clone();
                self.aninhar(|vm| fun(vm, &args))
            }
            Valor::Metodo(m) => {
                let mut a = vec![m.receptor.clone()];
                a.extend(args);
                let fun = m.funcao.clone();
                self.call_value_kw(&fun, a, kwargs)
            }
            Valor::Tipo(t) => {
                let ctor = t.ctor.clone();
                self.call_value_kw(&ctor, args, kwargs)
            }
            Valor::Funcao(c) => {
                let mut args = args;
                if let Some(kw) = kwargs {
                    if !kw.is_empty() {
                        let (nomes, valores): (Vec<String>, Vec<Valor>) = kw.into_iter().unzip();
                        args = bind_kwargs(c, args, &nomes, valores)?;
                    }
                }
                let c = c.clone();
                self.aninhar(move |vm| {
                    let fnpos = vm.pilha.len();
                    vm.pilha.push(Valor::Nulo);
                    let n = args.len();
                    vm.pilha.extend(args);
                    if let Err(e) = vm.new_frame(c, fnpos, n) {
                        vm.pilha.truncate(fnpos);
                        return Err(e);
                    }
                    let stop = vm.frames.len() - 1;
                    let r = vm.executar(stop);
                    if r.is_err() {
                        vm.cortar_quadros(stop);
                        vm.pilha.truncate(fnpos);
                    }
                    r
                })
            }
            _ => Err(falha("G306", format!("Tentou chamar {} como se fosse uma função.", artigo_de(f)))),
        }
    }

    fn aninhar<T>(&mut self, f: impl FnOnce(&mut Vm) -> Res<T>) -> Res<T> {
        if self.aninhamento >= MAX_ANINHAMENTO_NATIVO {
            return Err(falha("G311", "Estouro de pilha: há estruturas ou chamadas aninhadas demais."));
        }
        self.aninhamento += 1;
        let r = f(self);
        self.aninhamento -= 1;
        r
    }

    /// Prepara um quadro para a função `c`, cujos `n` argumentos já estão na pilha logo depois
    /// da posição `fnpos` (a posição da própria função).
    #[inline]
    fn new_frame(&mut self, c: Rc<Closure>, fnpos: usize, n: usize) -> Res<()> {
        let co = &c.code;
        let nparams = co.params.len();
        let base = fnpos + 1;
        if n != nparams {
            if n > nparams {
                let plural = if nparams == 1 { "argumento" } else { "argumentos" };
                let limite = if co.tem_padroes() { "no máximo " } else { "" };
                return Err(falha_s(
                    "G307",
                    format!("A função '{}' espera {}{} {}, mas recebeu {}.", co.name, limite, nparams, plural, n),
                    format!("Forma correta: {}({})", co.name, co.params.join(", ")),
                ));
            }
            for _ in n..nparams {
                self.pilha.push(Valor::SemValor);
            }
            for i in 0..nparams {
                if matches!(self.pilha[base + i], Valor::SemValor) && !co.defaults.get(i).copied().unwrap_or(false) {
                    return Err(falha_s(
                        "G307",
                        format!("Falta o argumento '{}' na chamada de '{}'.", co.params[i], co.name),
                        format!("Forma correta: {}({})", co.name, co.params.join(", ")),
                    ));
                }
            }
        }
        if co.typed() {
            for i in 0..nparams {
                if let Some(spec) = &co.param_types[i] {
                    let v = &self.pilha[base + i];
                    if matches!(v, Valor::SemValor) {
                        continue;
                    }
                    let b = bit_de(v);
                    if b != 0 && spec.mascara & b != 0 {
                        continue;
                    }
                    match coerce(v.clone(), spec) {
                        Some(cv) => self.pilha[base + i] = cv,
                        None => {
                            let v = &self.pilha[base + i];
                            return Err(falha(
                                "G308",
                                format!(
                                    "O parâmetro '{}' da função '{}' espera {}, mas recebeu {}.",
                                    co.params[i],
                                    co.name,
                                    describe_spec(&spec.nomes),
                                    artigo_de(v)
                                ),
                            ));
                        }
                    }
                }
            }
        }
        if self.frames.len() >= self.max_frames {
            return Err(falha_s(
                "G311",
                format!("Estouro de pilha: mais de {} chamadas de função aninhadas.", self.max_frames),
                "Isso costuma indicar uma recursão sem caso base (a função chama a si mesma para sempre). \
                 Verifique a condição de parada. Se a recursão profunda for intencional, aumente o limite \
                 com a opção --limite-pilha.",
            ));
        }
        for _ in nparams.max(n)..co.nlocals {
            self.pilha.push(Valor::Nulo);
        }
        self.frames.push(Quadro { func: c, pc: 0, base, inicio: fnpos });
        Ok(())
    }

    fn import_module(&mut self, index: usize) -> Res<Valor> {
        let entry = self.module_table[index].clone();
        if let Some(m) = self.loaded_modules.get(&entry.name) {
            return Ok(Valor::Modulo(m.clone()));
        }
        let globais = Globais::novas();
        let m = Rc::new(Modulo {
            id: novo_id_tipo(),
            name: entry.name.clone(),
            globals: globais.clone(),
            exports: entry.exports.iter().map(|e| (canonico(e), e.clone())).collect(),
            ready: std::cell::Cell::new(false),
        });
        self.loaded_modules.insert(entry.name.clone(), m.clone());
        let stop = self.frames.len();
        let inicio = self.pilha.len();
        for _ in 0..entry.code.nlocals {
            self.pilha.push(Valor::Nulo);
        }
        let q = self.quadro_de_modulo(&entry.code, &globais, inicio);
        self.frames.push(q);
        match self.executar(stop) {
            Ok(_) => {}
            Err(e) => {
                self.cortar_quadros(stop);
                self.pilha.truncate(inicio);
                self.loaded_modules.remove(&entry.name);
                return Err(e);
            }
        }
        m.ready.set(true);
        Ok(Valor::Modulo(m))
    }

    fn undefined_global(nome: &str) -> Falha {
        falha_s(
            "G301",
            format!("A variável \"{}\" ainda não tem valor neste ponto da execução.", nome),
            "Ela é definida mais adiante no programa. Defina-a antes de executar o código que a utiliza.",
        )
    }

    fn user_error(&self, value: Valor) -> Res<Falha> {
        let message = match &value {
            Valor::Mapa(m) => match m.obter_texto("mensagem") {
                Some(msg) => display(&msg)?,
                None => repr_value(&value)?,
            },
            _ => display(&value)?,
        };
        let mut e = GaloErro::execucao("G400", message);
        e.value = Some(value);
        Ok(Falha::Erro(Box::new(e)))
    }

    fn error_value(err: &GaloErro) -> Valor {
        if let Some(v @ Valor::Mapa(_)) = &err.value {
            return v.clone();
        }
        let m = Valor::mapa_de(vec![
            ("mensagem", Valor::texto(err.message.clone())),
            ("código", Valor::texto(err.code.clone())),
            ("linha", match err.line {
                Some(l) => Valor::Int(l),
                None => Valor::Nulo,
            }),
        ]);
        if let Some(v) = &err.value {
            if let Valor::Mapa(mm) = &m {
                mm.por_texto("valor", v.clone());
            }
        }
        m
    }

    fn line_of(f: &Quadro) -> Option<i64> {
        let idx = (f.pc as i64 - 2).div_euclid(2);
        let pos = &f.func.code.positions;
        if idx >= 0 && (idx as usize) < pos.len() {
            Some(pos[idx as usize].0 as i64)
        } else {
            None
        }
    }

    pub fn attach(&self, err: &mut GaloErro) {
        if self.frames.is_empty() {
            return;
        }
        if err.line.is_none() {
            let f = self.frames.last().unwrap();
            let code = &f.func.code;
            let idx = (f.pc as i64 - 2).div_euclid(2);
            if idx >= 0 && (idx as usize) < code.positions.len() {
                let (l, c) = code.positions[idx as usize];
                err.line = Some(l as i64);
                err.col = Some(c as i64);
            }
            if err.file.as_deref().map_or(true, |s| s.is_empty()) {
                err.file = Some(code.filename.clone());
            }
        }
        if err.trace.is_empty() {
            err.trace = self.frames.iter().map(|f| (f.func.code.name.clone(), Self::line_of(f))).collect();
        }
    }

    /// Remove os quadros a partir de `n` (e os blocos `tente` que pertenciam a eles).
    fn cortar_quadros(&mut self, n: usize) {
        self.frames.truncate(n);
        while self.tratadores.last().map_or(false, |t| t.quadro >= n) {
            self.tratadores.pop();
        }
    }

    fn unwind(&mut self, err: &GaloErro, stop: usize) -> bool {
        while self.frames.len() > stop {
            let topo = self.frames.len() - 1;
            while self.tratadores.last().map_or(false, |t| t.quadro > topo) {
                self.tratadores.pop();
            }
            if self.tratadores.last().map_or(false, |t| t.quadro == topo) {
                let t = self.tratadores.pop().unwrap();
                self.frames[topo].pc = t.alvo;
                self.pilha.truncate(t.altura);
                let v = Self::error_value(err);
                self.pilha.push(v);
                return true;
            }
            let f = self.frames.pop().unwrap();
            self.pilha.truncate(f.inicio);
        }
        false
    }

    /// Executa até o quadro `stop` retornar.
    pub fn executar(&mut self, stop: usize) -> Res<Valor> {
        loop {
            match self.rodar(stop) {
                Ok(v) => return Ok(v),
                Err(Falha::Erro(mut e)) => {
                    self.attach(&mut e);
                    if !self.unwind(&e, stop) {
                        return Err(Falha::Erro(e));
                    }
                }
                Err(outra) => return Err(outra),
            }
        }
    }

    // Pilha sem conferências, usada só dentro de `rodar`. Os limites são garantidos pela
    // análise de cada código (Codigo::profundidade: nunca desempilha além do que empilhou,
    // índices de variáveis válidos) e pela reserva feita ao carregar cada quadro, que deixa
    // espaço para a profundidade máxima de operandos. A capacidade da pilha nunca diminui.

    #[inline(always)]
    unsafe fn pop(&mut self) -> Valor {
        let l = self.pilha.len() - 1;
        self.pilha.set_len(l);
        self.pilha.as_ptr().add(l).read()
    }

    #[inline(always)]
    unsafe fn topo(&mut self) -> &mut Valor {
        let l = self.pilha.len();
        &mut *self.pilha.as_mut_ptr().add(l - 1)
    }

    #[inline(always)]
    unsafe fn empilhar(&mut self, v: Valor) {
        let l = self.pilha.len();
        debug_assert!(l < self.pilha.capacity());
        self.pilha.as_mut_ptr().add(l).write(v);
        self.pilha.set_len(l + 1);
    }

    #[inline(always)]
    unsafe fn em(&mut self, i: usize) -> &mut Valor {
        debug_assert!(i < self.pilha.len());
        &mut *self.pilha.as_mut_ptr().add(i)
    }

    /// Remove da pilha tudo a partir de `inicio` (os valores triviais não precisam ser liberados).
    #[inline(always)]
    fn encolher(&mut self, inicio: usize) {
        let len = self.pilha.len();
        if inicio >= len {
            return;
        }
        unsafe {
            self.pilha.set_len(inicio);
            let p = self.pilha.as_mut_ptr();
            for i in inicio..len {
                let v = &mut *p.add(i);
                if !v.trivial() {
                    std::ptr::drop_in_place(v);
                }
            }
        }
    }

    /// Comparação entre dois inteiros ou dois decimais (o mesmo resultado das instruções LT...NE);
    /// None para os outros tipos, que seguem pelo caminho geral.
    #[inline(always)]
    fn comparar_rapido(o: u32, a: &Valor, b: &Valor) -> Option<bool> {
        match (a, b) {
            (Valor::Int(x), Valor::Int(y)) => Some(match o {
                op::LT => x < y,
                op::LE => x <= y,
                op::GT => x > y,
                op::GE => x >= y,
                op::EQ => x == y,
                _ => x != y,
            }),
            (Valor::Dec(x), Valor::Dec(y)) => Some(match o {
                op::LT => x < y,
                op::LE => x <= y,
                op::GT => x > y,
                op::GE => x >= y,
                op::EQ => x == y,
                _ => x != y,
            }),
            _ => None,
        }
    }

    /// O laço principal: roda até o quadro `stop` retornar ou um erro acontecer.
    fn rodar(&mut self, stop: usize) -> Res<Valor> {
        let mut fi: usize;
        let mut base: usize;
        let mut pc: usize;
        let mut code: &Codigo;
        let mut ins: &[u32];
        let mut lig: &Ligacao;
        let mut cells: &[Rc<Celula>];

        macro_rules! carregar {
            () => {{
                fi = self.frames.len() - 1;
                let q = &self.frames[fi];
                base = q.base;
                pc = q.pc;
                // SAFETY: o quadro guarda o Rc<Closure>; ele só é removido depois de carregar
                // o quadro seguinte.
                #[allow(unused_unsafe)]
                let f: &Closure = unsafe { solto(&*q.func) };
                code = &f.code;
                ins = code.rapido();
                lig = &f.lig;
                cells = &f.cells;
                match code.profundidade() {
                    Some(p) => {
                        if self.pilha.capacity() - self.pilha.len() < p + 2 {
                            self.pilha.reserve(p + 64);
                        }
                    }
                    None => {
                        return Err(Falha::Interna(format!(
                            "bytecode inválido na função '{}': a pilha de operandos fica inconsistente",
                            code.name
                        )));
                    }
                }
            }};
        }
        carregar!();
        macro_rules! conferir {
            () => {
                if crate::interrupcao::atencao() {
                    crate::interrupcao::limpar_atencao();
                    if crate::interrupcao::interrompido() {
                        crate::interrupcao::limpar();
                        erro!(Falha::Interrupcao);
                    }
                    if crate::coletor::pendente() {
                        crate::coletor::coletar();
                    }
                }
            };
        }

        macro_rules! t {
            ($e:expr) => {
                match $e {
                    Ok(v) => v,
                    Err(f) => {
                        self.frames[fi].pc = pc;
                        return Err(f);
                    }
                }
            };
        }
        macro_rules! erro {
            ($e:expr) => {{
                self.frames[fi].pc = pc;
                return Err($e);
            }};
        }
        macro_rules! aritmetica {
            ($checked:ident, $sym:tt, $lento:path) => {{
                let l = self.pilha.len();
                let p = self.pilha.as_mut_ptr();
                let a = &mut *p.add(l - 2);
                let b = &*p.add(l - 1);
                let rapido = match (&*a, b) {
                    (Valor::Int(x), Valor::Int(y)) => x.$checked(*y).map(Valor::Int),
                    (Valor::Dec(x), Valor::Dec(y)) => {
                        let r = *x $sym *y;
                        if r.is_finite() {
                            Some(Valor::Dec(r))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                match rapido {
                    // os dois operandos são triviais: basta sobrescrever
                    Some(r) => {
                        self.pilha.set_len(l - 1);
                        std::ptr::write(a, r);
                    }
                    None => {
                        let b = self.pop();
                        let a = self.topo();
                        let r = t!($lento(a, &b));
                        *self.topo() = r;
                    }
                }
            }};
        }

        loop { unsafe {
            // SAFETY: a análise de profundidade garante que todo pc alcançável está no código.
            let o = *ins.get_unchecked(pc);
            let arg = *ins.get_unchecked(pc + 1) as usize;
            pc += 2;
            match o {
                // ---- sequências fundidas (Codigo::rapido); sem o caminho rápido, fazem só o
                // LOAD_LOCAL da primeira instrução e o resto segue pelas instruções originais
                op::Q_SOMA_LOCAL => {
                    // a += c / a -= c com inteiros
                    if let (Valor::Int(x), Const::V(Valor::Int(c))) =
                        (&*self.em(base + arg), code.consts.get_unchecked(*ins.get_unchecked(pc + 1) as usize))
                    {
                        let r = if *ins.get_unchecked(pc + 2) == op::ADD { x.checked_add(*c) } else { x.checked_sub(*c) };
                        if let Some(r) = r {
                            *self.em(base + arg) = Valor::Int(r);
                            pc += 6;
                            continue;
                        }
                    }
                    let v = self.em(base + arg).copia();
                    self.empilhar(v);
                }
                op::Q_INDICE_LOCAIS | op::Q_INDICE_CONST => {
                    // lista[i] (i local ou constante), sem copiar a referência da lista
                    let p = self.pilha.as_ptr();
                    let indice: &Valor = if o == op::Q_INDICE_LOCAIS {
                        &*p.add(base + *ins.get_unchecked(pc + 1) as usize)
                    } else {
                        match code.consts.get_unchecked(*ins.get_unchecked(pc + 1) as usize) {
                            Const::V(v) => v,
                            _ => &Valor::Nulo,
                        }
                    };
                    let item = match (&*p.add(base + arg), indice) {
                        (Valor::Lista(l), Valor::Int(k)) => {
                            let itens = l.itens.borrow();
                            if *k > 0 && (*k as usize) <= itens.len() {
                                Some(itens[*k as usize - 1].copia())
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(v) = item {
                        pc += 4;
                        self.empilhar(v);
                        continue;
                    }
                    let v = self.em(base + arg).copia();
                    self.empilhar(v);
                }
                op::Q_COMPARA_LOCAIS | op::Q_COMPARA_CONST => {
                    // a < b (ou <=, >, >=, ==, !=) seguido do desvio do se/enquanto
                    let p = self.pilha.as_ptr();
                    let a = &*p.add(base + arg);
                    let b: &Valor = if o == op::Q_COMPARA_LOCAIS {
                        &*p.add(base + *ins.get_unchecked(pc + 1) as usize)
                    } else {
                        match code.consts.get_unchecked(*ins.get_unchecked(pc + 1) as usize) {
                            Const::V(v) => v,
                            _ => &Valor::Nulo,
                        }
                    };
                    if let Some(r) = Self::comparar_rapido(*ins.get_unchecked(pc + 2), a, b) {
                        pc = if r { pc + 6 } else { *ins.get_unchecked(pc + 5) as usize };
                        continue;
                    }
                    let v = self.em(base + arg).copia();
                    self.empilhar(v);
                }
                op::LOAD_LOCAL => {
                    // fusão com o GET_FIELD seguinte (`variável.campo` de um registro cujo tipo já
                    // está no cache da instrução): empilha só o valor do campo, sem copiar o registro
                    if *ins.get_unchecked(pc) == op::GET_FIELD {
                        let campo = match &*self.em(base + arg) {
                            Valor::Registro(r) => {
                                let (id, i) = code.cache_campo(pc / 2).get();
                                if id == r.tipo.id && i & CACHE_METODO == 0 {
                                    r.valores.borrow().get(i as usize).map(|v| v.copia())
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(v) = campo {
                            pc += 2;
                            self.empilhar(v);
                            continue;
                        }
                    }
                    let v = self.em(base + arg).copia();
                    self.empilhar(v);
                }
                op::CONST => match code.consts.get_unchecked(arg) {
                    Const::V(v) => self.empilhar(v.copia()),
                    _ => erro!(Falha::Interna("constante inválida".into())),
                },
                op::STORE_LOCAL => {
                    let v = self.pop();
                    atribuir(self.em(base + arg), v);
                }
                op::LOAD_GLOBAL => {
                    let v = lig.globais.ler(*lig.slots.get_unchecked(arg));
                    if let Valor::SemValor = v {
                        match &lig.internas[arg] {
                            Some(b) => self.empilhar(b.clone()),
                            None => erro!(Self::undefined_global(&code.names[arg])),
                        }
                    } else {
                        self.empilhar(v);
                    }
                }
                op::JUMP_IF_FALSE => match self.pop() {
                    Valor::Bool(false) => pc = arg,
                    Valor::Bool(true) => {}
                    v => {
                        t!(ops::require_bool(&v, "A condição"));
                    }
                },
                op::JUMP => {
                    if arg < pc {
                        conferir!();
                    }
                    pc = arg;
                }
                op::FOR_ITER => {
                    // caminhos rápidos: faixa de inteiros e lista, com o STORE_LOCAL seguinte embutido
                    if let Valor::Iter(it) = self.topo() {
                        let proximo = match &mut **it {
                            Iterador::Faixa { atual, fim, passo, acabou } => {
                                if !*acabou && (if *passo > 0 { *atual <= *fim } else { *atual >= *fim }) {
                                    let v = *atual;
                                    match atual.checked_add(*passo) {
                                        Some(n) => *atual = n,
                                        None => *acabou = true,
                                    }
                                    Some(Valor::Int(v))
                                } else {
                                    None
                                }
                            }
                            Iterador::Lista { itens, pos } => match itens.get(*pos) {
                                Some(v) => {
                                    *pos += 1;
                                    Some(v.clone())
                                }
                                None => None,
                            },
                            _ => None,
                        };
                        if let Some(v) = proximo {
                            if *ins.get_unchecked(pc) == op::STORE_LOCAL {
                                let local = *ins.get_unchecked(pc + 1) as usize;
                                pc += 2;
                                atribuir(self.em(base + local), v);
                            } else {
                                self.empilhar(v);
                            }
                            continue;
                        }
                    }
                    let r = match self.topo() {
                        Valor::Iter(it) => match &mut **it {
                            Iterador::Faixa { atual, fim, passo, acabou } => {
                                if !*acabou && (if *passo > 0 { *atual <= *fim } else { *atual >= *fim }) {
                                    let v = *atual;
                                    match atual.checked_add(*passo) {
                                        Some(n) => *atual = n,
                                        None => *acabou = true,
                                    }
                                    Proximo::Um(Valor::Int(v))
                                } else {
                                    *acabou = true;
                                    Proximo::Fim
                                }
                            }
                            outro => t!(ops::proximo(outro)),
                        },
                        _ => erro!(Falha::Interna("FOR_ITER sem iterador".into())),
                    };
                    match r {
                        Proximo::Um(v) => self.empilhar(v),
                        Proximo::Fim => {
                            self.pop();
                            pc = arg;
                        }
                        Proximo::Dois(..) => erro!(Falha::Interna("FOR_ITER com pares".into())),
                    }
                }
                op::STORE_GLOBAL => {
                    let slot = *lig.slots.get_unchecked(arg);
                    if !lig.globais.eh_definida(slot) {
                        erro!(Self::undefined_global(&code.names[arg]));
                    }
                    let v = self.pop();
                    lig.globais.gravar(slot, v);
                }
                op::ADD => aritmetica!(checked_add, +, ops::op_add),
                op::SUB => aritmetica!(checked_sub, -, ops::op_sub),
                op::MUL => aritmetica!(checked_mul, *, ops::op_mul),
                op::LT | op::LE | op::GT | op::GE => {
                    let l = self.pilha.len();
                    let p = self.pilha.as_mut_ptr();
                    let rapido = match (&*p.add(l - 2), &*p.add(l - 1)) {
                        (Valor::Int(x), Valor::Int(y)) => Some(match o {
                            op::LT => x < y,
                            op::LE => x <= y,
                            op::GT => x > y,
                            _ => x >= y,
                        }),
                        (Valor::Dec(x), Valor::Dec(y)) => Some(match o {
                            op::LT => x < y,
                            op::LE => x <= y,
                            op::GT => x > y,
                            _ => x >= y,
                        }),
                        _ => None,
                    };
                    if let Some(r) = rapido {
                        // comparação seguida de desvio (se/enquanto): sem empilhar o booleano
                        if *ins.get_unchecked(pc) == op::JUMP_IF_FALSE {
                            self.pilha.set_len(l - 2);
                            pc = if r { pc + 2 } else { *ins.get_unchecked(pc + 1) as usize };
                            continue;
                        }
                        self.pilha.set_len(l - 1);
                        std::ptr::write(p.add(l - 2), Valor::Bool(r));
                        continue;
                    }
                    let b = self.pop();
                    let a = self.topo();
                    let r = match (&*a, &b) {
                        _ => {
                            let a2 = a.clone();
                            t!(match o {
                                op::LT => ops::op_lt(&a2, &b),
                                op::LE => ops::op_le(&a2, &b),
                                op::GT => ops::op_gt(&a2, &b),
                                _ => ops::op_ge(&a2, &b),
                            })
                        }
                    };
                    *self.topo() = Valor::Bool(r);
                }
                op::EQ | op::NE => {
                    let b = self.pop();
                    let a = self.topo();
                    let igual = match (&*a, &b) {
                        (Valor::Int(x), Valor::Int(y)) => x == y,
                        (Valor::Texto(x), Valor::Texto(y)) => x.s == y.s,
                        (Valor::Bool(x), Valor::Bool(y)) => x == y,
                        (Valor::Dec(x), Valor::Dec(y)) => x == y,
                        // nulo só é igual a nulo (comparar com `nulo` é comum: fim de lista ligada, árvore)
                        (Valor::Nulo, outro) | (outro, Valor::Nulo) => matches!(outro, Valor::Nulo),
                        _ => {
                            let a2 = a.clone();
                            t!(equals(&a2, &b))
                        }
                    };
                    let r = if o == op::EQ { igual } else { !igual };
                    descartar(b);
                    if *ins.get_unchecked(pc) == op::JUMP_IF_FALSE {
                        descartar(self.pop());
                        pc = if r { pc + 2 } else { *ins.get_unchecked(pc + 1) as usize };
                        continue;
                    }
                    *self.topo() = Valor::Bool(r);
                }
                op::CALL => {
                    let fnpos = self.pilha.len() - arg - 1;
                    let mut n = arg;
                    // métodos ligados e tipos de registro viram a Closure que será executada
                    loop {
                        match &self.pilha[fnpos] {
                            Valor::Metodo(m) => {
                                let (rec, fun) = (m.receptor.clone(), m.funcao.clone());
                                self.pilha[fnpos] = fun;
                                self.pilha.insert(fnpos + 1, rec);
                                n += 1;
                            }
                            Valor::Tipo(ti) => {
                                let ctor = ti.ctor.clone();
                                self.pilha[fnpos] = ctor;
                            }
                            _ => break,
                        }
                    }
                    match self.em(fnpos) {
                        Valor::Funcao(c) => {
                            let c = c.clone();
                            self.frames.get_unchecked_mut(fi).pc = pc;
                            // caminho rápido: número certo de argumentos, tipos já corretos
                            let co = &c.code;
                            if n == co.params.len() && self.frames.len() < self.max_frames && {
                                !co.typed()
                                    || co.param_types.iter().enumerate().all(|(i, spec)| match spec {
                                        None => true,
                                        Some(sp) => aceita(sp, &*self.pilha.as_ptr().add(fnpos + 1 + i)),
                                    })
                            } {
                                for _ in n..co.nlocals {
                                    self.pilha.push(Valor::Nulo);
                                }
                                self.frames.push(Quadro { func: c, pc: 0, base: fnpos + 1, inicio: fnpos });
                                carregar!();
                                conferir!();
                                continue;
                            }
                            if let Err(e) = self.new_frame(c, fnpos, n) {
                                self.pilha.truncate(fnpos);
                                return Err(e);
                            }
                            carregar!();
                        }
                        Valor::Nativa(_) => {
                            // tira a função e os argumentos da pilha movendo os bytes (sem clonar a
                            // função nem passar pelo Drain): a pilha acaba em fnpos
                            let l = self.pilha.len();
                            let k = l - fnpos - 1;
                            let mut args = self.args_livres.pop().unwrap_or_default();
                            args.reserve(k);
                            let p = self.pilha.as_mut_ptr();
                            let nat = match p.add(fnpos).read() {
                                Valor::Nativa(x) => x,
                                _ => std::hint::unreachable_unchecked(),
                            };
                            std::ptr::copy_nonoverlapping(p.add(fnpos + 1), args.as_mut_ptr(), k);
                            args.set_len(k);
                            self.pilha.set_len(fnpos);
                            self.frames.get_unchecked_mut(fi).pc = pc;
                            let r = if n < nat.min_args || nat.max_args.map_or(false, |m| n > m) {
                                check_native_arity(&nat, n).map(|()| Valor::Nulo)
                            } else {
                                (nat.fun)(self, &args)
                            };
                            args.clear();
                            if args.capacity() <= 64 && self.args_livres.len() < 64 {
                                self.args_livres.push(args);
                            }
                            let r = t!(r);
                            self.empilhar(r);
                        }
                        f => {
                            let f = f.clone();
                            self.pilha.truncate(fnpos);
                            erro!(falha_s(
                                "G306",
                                format!("Tentou chamar {} como se fosse uma função.", artigo_de(&f)),
                                "Só funções podem ser chamadas com parênteses: nome(argumentos).",
                            ));
                        }
                    }
                    conferir!();
                }
                op::RETURN => {
                    let mut v = self.pop();
                    if let Some(rt) = &code.return_type {
                        let b = bit_de(&v);
                        if !(b != 0 && rt.mascara & b != 0) {
                            match coerce(v.clone(), rt) {
                                Some(c) => v = c,
                                None => {
                                    if arg == 1 {
                                        erro!(falha_s(
                                            "G309",
                                            format!(
                                                "A função '{}' deveria retornar {}, mas terminou sem executar 'retorne'.",
                                                code.name,
                                                describe_spec(&rt.nomes)
                                            ),
                                            "Garanta que todos os caminhos da função terminem com 'retorne <valor>'.",
                                        ));
                                    }
                                    erro!(falha(
                                        "G309",
                                        format!(
                                            "A função '{}' deveria retornar {}, mas retornou {}.",
                                            code.name,
                                            describe_spec(&rt.nomes),
                                            artigo_de(&v)
                                        ),
                                    ));
                                }
                            }
                        }
                    }
                    let f = self.frames.pop().unwrap();
                    if let Some(t) = self.tratadores.last() {
                        // `retorne` dentro de um `tente`: o bloco deixa de valer
                        if t.quadro >= fi {
                            self.cortar_quadros(fi);
                        }
                    }
                    self.encolher(f.inicio);
                    if self.frames.len() == stop {
                        return Ok(v);
                    }
                    self.empilhar(v);
                    carregar!();
                    drop(f);
                }
                op::INDEX => {
                    let i = self.pop();
                    let o = self.topo();
                    let rapido = match (&*o, &i) {
                        (Valor::Lista(l), Valor::Int(k)) => {
                            let itens = l.itens.borrow();
                            if *k > 0 && (*k as usize) <= itens.len() {
                                Some(itens[*k as usize - 1].copia())
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(v) = rapido {
                        // caminho rápido: só a referência da lista e um inteiro saem da pilha
                        if let Valor::Lista(l) = std::mem::replace(self.topo(), v) {
                            drop(l);
                        }
                        std::mem::forget(i);
                        continue;
                    }
                    let o2 = o.clone();
                    let r = t!(ops::index_get(&o2, &i));
                    *self.topo() = r;
                }
                op::STORE_INDEX => {
                    let v = self.pop();
                    let i = self.pop();
                    let obj = self.pop();
                    if let (Valor::Lista(l), Valor::Int(k)) = (&obj, &i) {
                        let k = *k;
                        l.recebe(&v);
                        let mut itens = l.itens.borrow_mut();
                        if k > 0 && (k as usize) <= itens.len() {
                            let antigo = std::mem::replace(&mut itens[k as usize - 1], v);
                            drop(itens);
                            descartar(antigo);
                            // o índice é um inteiro; da lista, só a referência sai da pilha
                            std::mem::forget(i);
                            if let Valor::Lista(l) = obj {
                                drop(l);
                            }
                            continue;
                        }
                    }
                    t!(ops::index_set(&obj, &i, v));
                }
                op::LOAD_CELL => {
                    let v = match &self.pilha[base + arg] {
                        Valor::Celula(c) => c.valor.borrow().clone(),
                        _ => erro!(Falha::Interna("LOAD_CELL sem célula".into())),
                    };
                    if let Valor::SemValor = v {
                        erro!(falha("G318", format!("'{}' foi usada antes de receber um valor.", code.local_names[arg])));
                    }
                    self.empilhar(v);
                }
                op::LOAD_FREE => {
                    let v = cells[arg].valor.borrow().clone();
                    if let Valor::SemValor = v {
                        erro!(falha_s(
                            "G318",
                            format!("'{}' foi usada antes de receber um valor.", code.free_names[arg]),
                            "A função foi chamada antes de a variável ser definida.",
                        ));
                    }
                    self.empilhar(v);
                }
                op::STORE_CELL => {
                    let v = self.pop();
                    match &self.pilha[base + arg] {
                        Valor::Celula(c) => {
                            let antigo = std::mem::replace(&mut *c.valor.borrow_mut(), v);
                            drop(antigo);
                        }
                        _ => erro!(Falha::Interna("STORE_CELL sem célula".into())),
                    }
                }
                op::STORE_FREE => {
                    let v = self.pop();
                    let antigo = std::mem::replace(&mut *cells[arg].valor.borrow_mut(), v);
                    drop(antigo);
                }
                op::FOR_ITER2 => {
                    let r = match self.topo() {
                        Valor::Iter(it) => t!(ops::proximo(it)),
                        _ => erro!(Falha::Interna("FOR_ITER2 sem iterador".into())),
                    };
                    match r {
                        Proximo::Dois(a, b) => {
                            self.empilhar(a);
                            self.empilhar(b);
                        }
                        Proximo::Fim => {
                            self.pop();
                            pc = arg;
                        }
                        Proximo::Um(_) => erro!(Falha::Interna("FOR_ITER2 sem pares".into())),
                    }
                }
                op::POP => {
                    descartar(self.pop());
                }
                op::DUP => {
                    let v = self.topo().clone();
                    self.empilhar(v);
                }
                op::DEFINE_GLOBAL => {
                    let v = self.pop();
                    let slot = lig.slots[arg];
                    lig.globais.gravar(slot, v);
                    lig.globais.nomes.borrow_mut()[slot] = code.names[arg].clone();
                }
                op::MAKE_CELL => {
                    self.pilha[base + arg] = Valor::Celula(nova_celula(Valor::SemValor));
                }
                op::BOX_LOCAL => {
                    let v = std::mem::replace(&mut self.pilha[base + arg], Valor::Nulo);
                    self.pilha[base + arg] = Valor::Celula(nova_celula(v));
                }
                op::DIV => {
                    const EXATO: u64 = 1 << 53;
                    let l = self.pilha.len();
                    let p = self.pilha.as_mut_ptr();
                    let rapido = match (&*p.add(l - 2), &*p.add(l - 1)) {
                        (Valor::Dec(x), Valor::Dec(y)) if *y != 0.0 => Some(*x / *y),
                        (Valor::Int(x), Valor::Int(y)) if *y != 0 && x.unsigned_abs() <= EXATO && y.unsigned_abs() <= EXATO => {
                            Some(*x as f64 / *y as f64)
                        }
                        (Valor::Dec(x), Valor::Int(y)) if *y != 0 && y.unsigned_abs() <= EXATO => Some(*x / *y as f64),
                        (Valor::Int(x), Valor::Dec(y)) if *y != 0.0 && x.unsigned_abs() <= EXATO => Some(*x as f64 / *y),
                        _ => None,
                    };
                    if let Some(r) = rapido {
                        if r.is_finite() {
                            self.pilha.set_len(l - 1);
                            std::ptr::write(p.add(l - 2), Valor::Dec(r));
                            continue;
                        }
                    }
                    let b = self.pop();
                    let a = self.topo();
                    let r = t!(ops::op_div(a, &b));
                    *self.topo() = r;
                }
                op::IDIV => {
                    let l = self.pilha.len();
                    let p = self.pilha.as_mut_ptr();
                    if let (Valor::Int(x), Valor::Int(y)) = (&*p.add(l - 2), &*p.add(l - 1)) {
                        if *y != 0 {
                            if let Some(r) = crate::num::piso_div_i64(*x, *y) {
                                self.pilha.set_len(l - 1);
                                std::ptr::write(p.add(l - 2), Valor::Int(r));
                                continue;
                            }
                        }
                    }
                    let b = self.pop();
                    let a = self.topo();
                    let r = t!(ops::op_idiv(a, &b));
                    *self.topo() = r;
                }
                op::MOD => {
                    let b = self.pop();
                    let a = self.topo();
                    let r = match (&*a, &b) {
                        (Valor::Int(x), Valor::Int(y)) if *y > 0 => Valor::Int(x.rem_euclid(*y)),
                        _ => t!(ops::op_mod(a, &b)),
                    };
                    *self.topo() = r;
                }
                op::POW => {
                    let b = self.pop();
                    let a = self.topo();
                    let r = t!(ops::op_pow(a, &b));
                    *self.topo() = r;
                }
                op::NEG => {
                    let a = self.topo();
                    let r = t!(ops::op_neg(a));
                    *self.topo() = r;
                }
                op::POS => {
                    let a = self.topo();
                    let r = t!(ops::op_pos(a));
                    *self.topo() = r;
                }
                op::NOT => {
                    let a = self.topo();
                    let r = t!(ops::op_not(a));
                    *self.topo() = r;
                }
                op::IN => {
                    let b = self.pop();
                    let a = self.topo().clone();
                    let r = t!(ops::op_in(&a, &b));
                    *self.topo() = Valor::Bool(r);
                }
                op::JUMP_IF_FALSE_KEEP => match &*self.topo() {
                    Valor::Bool(false) => pc = arg,
                    Valor::Bool(true) => {
                        self.pop();
                    }
                    v => {
                        let v = v.clone();
                        t!(ops::require_bool(&v, "Cada lado do operador 'e'"));
                    }
                },
                op::JUMP_IF_TRUE_KEEP => match &*self.topo() {
                    Valor::Bool(true) => pc = arg,
                    Valor::Bool(false) => {
                        self.pop();
                    }
                    v => {
                        let v = v.clone();
                        t!(ops::require_bool(&v, "Cada lado do operador 'ou'"));
                    }
                },
                op::CHECK_BOOL => {
                    let v = &*self.topo();
                    if !matches!(v, Valor::Bool(_)) {
                        let v = v.clone();
                        let nome = if arg == 2 { "ou" } else { "e" };
                        t!(ops::require_bool(&v, &format!("Cada lado do operador '{}'", nome)));
                    }
                }
                op::BUILD_LIST => {
                    // move os `arg` valores do topo da pilha para a lista nova (sem o Drain)
                    let inicio = self.pilha.len() - arg;
                    let mut itens: Vec<Valor> = Vec::with_capacity(arg);
                    std::ptr::copy_nonoverlapping(self.pilha.as_ptr().add(inicio), itens.as_mut_ptr(), arg);
                    itens.set_len(arg);
                    self.pilha.set_len(inicio);
                    self.empilhar(Valor::lista(itens));
                }
                op::BUILD_MAP => {
                    let inicio = self.pilha.len() - 2 * arg;
                    let itens: Vec<Valor> = self.pilha.drain(inicio..).collect();
                    let mut m = MapaInterno::default();
                    let mut it = itens.into_iter();
                    while let (Some(k), Some(v)) = (it.next(), it.next()) {
                        let c = t!(chave_valida(&k));
                        m.por_chave(c, k, v);
                    }
                    self.empilhar(Valor::mapa(m));
                }
                op::BUILD_STRING => {
                    let inicio = self.pilha.len() - arg;
                    let mut s = String::new();
                    for i in inicio..self.pilha.len() {
                        match &self.pilha[i] {
                            Valor::Texto(tx) => s.push_str(&tx.s),
                            Valor::Int(n) => escrever_inteiro(&mut s, *n),
                            v => {
                                let d = t!(display(v));
                                s.push_str(&d);
                            }
                        }
                    }
                    self.pilha.truncate(inicio);
                    self.empilhar(Valor::texto(s));
                }
                op::GET_FIELD => {
                    // caminho rápido: o mesmo tipo de registro (ou o mesmo módulo) da última vez
                    // nesta instrução; o cache guarda a posição do campo, do método ou da global
                    let cel = code.cache_campo(pc / 2 - 1);
                    let (id, i) = cel.get();
                    let rapido = match &*self.topo() {
                        Valor::Registro(r) if id == r.tipo.id => {
                            if i & CACHE_METODO == 0 {
                                r.valores.borrow().get(i as usize).map(|v| v.copia())
                            } else {
                                r.tipo.methods.get((i & !CACHE_METODO) as usize).map(|(_, f)| metodo_de(r, f))
                            }
                        }
                        Valor::Modulo(m) if id == m.id => {
                            let v = m.globals.ler(i as usize);
                            if matches!(v, Valor::SemValor) {
                                None
                            } else {
                                Some(v)
                            }
                        }
                        _ => None,
                    };
                    if let Some(v) = rapido {
                        *self.topo() = v;
                        continue;
                    }
                    let obj = self.pop();
                    let chave = code.keys()[arg].as_str();
                    let r = match &obj {
                        Valor::Registro(r) => {
                            if let Some(&i) = r.tipo.index.get(chave) {
                                cel.set((r.tipo.id, i as u32));
                                r.valores.borrow()[i].clone()
                            } else if let Some(mi) = r.tipo.methods.iter().position(|(k, _)| k == chave) {
                                cel.set((r.tipo.id, CACHE_METODO | mi as u32));
                                metodo_de(r, &r.tipo.methods[mi].1)
                            } else {
                                t!(self.field_get_k(&obj, &code.names[arg], chave))
                            }
                        }
                        Valor::Modulo(m) => {
                            let v = t!(module_get(m, &code.names[arg], chave));
                            if let Some(slot) = m.globals.indice_de(chave) {
                                cel.set((m.id, slot as u32));
                            }
                            v
                        }
                        _ => t!(self.field_get_k(&obj, &code.names[arg], chave)),
                    };
                    self.empilhar(r);
                }
                op::SET_FIELD => {
                    let v = self.pop();
                    let obj = self.pop();
                    if let Valor::Registro(r) = &obj {
                        let cel = code.cache_campo(pc / 2 - 1);
                        let (id, i) = cel.get();
                        let i = if id == r.tipo.id {
                            Some(i as usize)
                        } else {
                            let chave = &code.keys()[arg];
                            let i = r.tipo.index.get(chave.as_str()).copied();
                            if let Some(i) = i {
                                cel.set((r.tipo.id, i as u32));
                            }
                            i
                        };
                        if let Some(i) = i {
                            let ok = match r.tipo.specs.get(i) {
                                Some(None) => true,
                                Some(Some(spec)) => {
                                    let b = bit_de(&v);
                                    b != 0 && spec.mascara & b != 0
                                }
                                None => false,
                            };
                            if ok {
                                let mut valores = r.valores.borrow_mut();
                                if let Some(campo) = valores.get_mut(i) {
                                    let antigo = std::mem::replace(campo, v);
                                    drop(valores);
                                    descartar(antigo);
                                    if let Valor::Registro(r) = obj {
                                        drop(r);
                                    }
                                    continue;
                                }
                            }
                        }
                    }
                    t!(self.field_set_k(&obj, &code.names[arg], code.keys()[arg].as_str(), v));
                }
                op::MAKE_FUNCTION => {
                    let fco = match &code.consts[arg] {
                        Const::Codigo(c) => c.clone(),
                        _ => erro!(Falha::Interna("MAKE_FUNCTION sem código".into())),
                    };
                    let mut novas = Vec::with_capacity(fco.free_sources.len());
                    for &(kind, i) in &fco.free_sources {
                        if kind == 0 {
                            match &self.pilha[base + i] {
                                Valor::Celula(c) => novas.push(c.clone()),
                                _ => erro!(Falha::Interna("captura de variável sem célula".into())),
                            }
                        } else {
                            novas.push(cells[i].clone());
                        }
                    }
                    let globais = lig.globais.clone();
                    let l = self.ligacao(&fco, &globais);
                    let c = Rc::new(Closure { code: fco, cells: Rc::from(novas), globals: globais, lig: l });
                    crate::coletor::rastrear_funcao(&c);
                    self.empilhar(Valor::Funcao(c));
                }
                op::PRINT => {
                    let inicio = self.pilha.len() - arg;
                    let mut s = String::new();
                    for i in inicio..self.pilha.len() {
                        if i > inicio {
                            s.push(' ');
                        }
                        match &self.pilha[i] {
                            Valor::Texto(tx) => s.push_str(&tx.s),
                            v => {
                                let d = t!(display(v));
                                s.push_str(&d);
                            }
                        }
                    }
                    s.push('\n');
                    self.pilha.truncate(inicio);
                    self.write(&s);
                }
                op::PRINT_REPL => {
                    let v = self.pop();
                    if !matches!(v, Valor::Nulo) {
                        let s = t!(repr_value(&v));
                        self.write(&(s + "\n"));
                    }
                }
                op::ITER_PREPARE => {
                    let v = self.pop();
                    let it = t!(ops::make_iter(&v, arg == 1));
                    self.empilhar(it);
                }
                op::RANGE_PREPARE => {
                    let passo = if arg != 0 { Some(self.pop()) } else { None };
                    let fim = self.pop();
                    let ini = self.pop();
                    let it = t!(ops::make_range(&ini, &fim, passo.as_ref()));
                    self.empilhar(it);
                }
                op::REPEAT_PREPARE => {
                    let n = self.pop();
                    let it = t!(ops::make_repeat(&n));
                    self.empilhar(it);
                }
                op::SETUP_TRY => {
                    let h = self.pilha.len();
                    self.tratadores.push(Tratador { quadro: fi, alvo: arg, altura: h });
                }
                op::POP_TRY => {
                    if self.tratadores.last().map_or(false, |t| t.quadro == fi) {
                        self.tratadores.pop();
                    } else {
                        erro!(Falha::Interna("POP_TRY sem tratador".into()));
                    }
                }
                op::RAISE => {
                    let v = self.pop();
                    let e = t!(self.user_error(v));
                    erro!(e);
                }
                op::CHECK_TYPE => {
                    let tc = match &code.consts[arg] {
                        Const::Tipo(tc) => tc.clone(),
                        _ => erro!(Falha::Interna("CHECK_TYPE inválido".into())),
                    };
                    let v = self.topo().clone();
                    match coerce(v.clone(), &tc.spec) {
                        Some(c) => *self.topo() = c,
                        None => {
                            let label = crate::nomes::primeira_maiuscula(&tc.label);
                            erro!(falha(
                                "G315",
                                format!("{} é do tipo {}, mas recebeu {}.", label, describe_spec(&tc.spec.nomes), artigo_de(&v)),
                            ));
                        }
                    }
                }
                op::ARG_MISSING => {
                    let r = match &self.pilha[base + arg] {
                        Valor::SemValor => true,
                        Valor::Celula(c) => matches!(*c.valor.borrow(), Valor::SemValor),
                        _ => false,
                    };
                    self.empilhar(Valor::Bool(r));
                }
                op::CALL_KW => {
                    let info = match &code.consts[arg] {
                        Const::Chamada(c) => c.clone(),
                        _ => erro!(Falha::Interna("CALL_KW inválido".into())),
                    };
                    let total = info.npos + info.names.len();
                    let fnpos = self.pilha.len() - total - 1;
                    let mut valores: Vec<Valor> = self.pilha.drain(fnpos + 1..).collect();
                    let mut f = self.pop();
                    let nomeados = valores.split_off(info.npos);
                    let mut posicionais = valores;
                    loop {
                        match &f {
                            Valor::Metodo(m) => {
                                posicionais.insert(0, m.receptor.clone());
                                f = m.funcao.clone();
                            }
                            Valor::Tipo(ti) => f = ti.ctor.clone(),
                            _ => break,
                        }
                    }
                    let c = match &f {
                        Valor::Funcao(c) => c.clone(),
                        Valor::Nativa(n) => erro!(falha_s(
                            "G307",
                            format!("A função interna '{}' não aceita argumentos nomeados.", n.name),
                            format!("Forma de uso: {}", n.signature),
                        )),
                        _ => erro!(falha("G306", format!("Tentou chamar {} como se fosse uma função.", artigo_de(&f)))),
                    };
                    let args = t!(bind_kwargs(&c, posicionais, &info.names, nomeados));
                    let n = args.len();
                    self.pilha.push(Valor::Nulo);
                    self.pilha.extend(args);
                    self.frames[fi].pc = pc;
                    if let Err(e) = self.new_frame(c, fnpos, n) {
                        self.pilha.truncate(fnpos);
                        return Err(e);
                    }
                    carregar!();
                }
                op::NEW_RECORD => {
                    let inicio = self.pilha.len() - arg;
                    let valores: Vec<Valor> = self.pilha.drain(inicio..).collect();
                    let tipo = match self.pop() {
                        Valor::Tipo(t) => t,
                        _ => erro!(Falha::Interna("NEW_RECORD sem tipo".into())),
                    };
                    let r = Rc::new(Registro { tipo, valores: RefCell::new(valores) });
                    crate::coletor::rastrear_registro(&r);
                    self.empilhar(Valor::Registro(r));
                }
                op::MAKE_RECORD_TYPE => {
                    let info = match &code.consts[arg] {
                        Const::Registro(r) => r.clone(),
                        _ => erro!(Falha::Interna("MAKE_RECORD_TYPE inválido".into())),
                    };
                    let k = info.methods.len();
                    let inicio = self.pilha.len() - k;
                    let metodos: Vec<Valor> = self.pilha.drain(inicio..).collect();
                    let ctor = self.pop();
                    let mut methods: Vec<(String, Valor)> = Vec::new();
                    for (nome, m) in info.methods.iter().zip(metodos) {
                        let chave = canonico(nome);
                        if let Some(e) = methods.iter_mut().find(|(k, _)| *k == chave) {
                            e.1 = m;
                        } else {
                            methods.push((chave, m));
                        }
                    }
                    let mut index = novo_hashmap();
                    for (i, f) in info.fields.iter().enumerate() {
                        index.insert(canonico(f), i);
                    }
                    let t = Rc::new(TipoRegistro {
                        id: novo_id_tipo(),
                        name: info.name.clone(),
                        fields: info.fields.clone(),
                        specs: info.specs.clone(),
                        index,
                        campos_canon: info.fields.iter().map(|f| canonico(f)).collect(),
                        ctor,
                        methods,
                    });
                    crate::coletor::rastrear_tipo(&t);
                    self.empilhar(Valor::Tipo(t));
                }
                op::IMPORT_MODULE => {
                    self.frames[fi].pc = pc;
                    let m = t!(self.import_module(arg));
                    self.empilhar(m);
                }
                op::NOP => {}
                _ => erro!(Falha::Interna(format!("instrução desconhecida: {}", o))),
            }
        } }
    }

    // ------------------------------------------------------------ campos

    pub fn field_get(&mut self, obj: &Valor, name: &str) -> Res<Valor> {
        let key = canonical(name);
        self.field_get_k(obj, name, &key)
    }

    /// `obj.name`, com a chave canônica do nome já calculada (`key`).
    pub fn field_get_k(&mut self, obj: &Valor, name: &str, key: &str) -> Res<Valor> {
        match obj {
            Valor::Registro(r) => {
                if let Some(&i) = r.tipo.index.get(key) {
                    return Ok(r.valores.borrow()[i].clone());
                }
                if let Some(m) = r.tipo.metodo(key) {
                    return Ok(metodo_de(r, m));
                }
                Err(record_field_error(r, name))
            }
            Valor::Modulo(m) => module_get(m, name, key),
            Valor::Objeto(o) => {
                if let Some(m) = metodo_ligado(o, key) {
                    return Ok(m);
                }
                if let Some(g) = o.prop_chave(key) {
                    return g(self);
                }
                let mut opcoes = o.nomes_metodos();
                opcoes.sort();
                let mut e = GaloErro::execucao("G305", format!("Um {} não possui '{}'.", o.tipo, name));
                if !opcoes.is_empty() {
                    e.suggestion = Some(format!("Disponível: {}", opcoes.join(", ")));
                }
                Err(Falha::Erro(Box::new(e)))
            }
            Valor::Mapa(m) => {
                let k = m.m.borrow().achar_campo(name);
                match k {
                    Some(k) => Ok(m.obter(&k).unwrap_or(Valor::Nulo)),
                    None => {
                        let chaves: Vec<Valor> = m.m.borrow().chaves().into_iter().take(8).collect();
                        let mut reprs = Vec::new();
                        for c in &chaves {
                            reprs.push(repr_value(c)?);
                        }
                        let sugestao = if reprs.is_empty() {
                            "O mapa está vazio.".to_string()
                        } else {
                            format!("Campos existentes: {}", reprs.join(", "))
                        };
                        Err(falha_s("G305", format!("O mapa não possui o campo '{}'.", name), sugestao))
                    }
                }
            }
            _ => Err(falha_s(
                "G302",
                format!(
                    "O acesso com '.' (campo '{}') só funciona em mapas e registros, mas o valor é {}.",
                    name,
                    artigo_de(obj)
                ),
                "Para chamar uma função sobre o valor, use a forma função(valor), como tamanho(lista).",
            )),
        }
    }

    pub fn field_set(&mut self, obj: &Valor, name: &str, value: Valor) -> Res<()> {
        let key = canonical(name);
        self.field_set_k(obj, name, &key, value)
    }

    pub fn field_set_k(&mut self, obj: &Valor, name: &str, key: &str, value: Valor) -> Res<()> {
        match obj {
            Valor::Registro(r) => {
                let i = match r.tipo.index.get(key) {
                    Some(&i) => i,
                    None => {
                        if r.tipo.metodo(key).is_some() {
                            return Err(falha(
                                "G302",
                                format!("'{}' é um método de {} e não pode receber outro valor.", name, r.tipo.name),
                            ));
                        }
                        return Err(record_field_error(r, name));
                    }
                };
                let mut value = value;
                if let Some(spec) = &r.tipo.specs[i] {
                    match coerce(value.clone(), spec) {
                        Some(v) => value = v,
                        None => {
                            return Err(falha(
                                "G315",
                                format!(
                                    "O campo '{}' de {} é do tipo {}, mas recebeu {}.",
                                    r.tipo.fields[i],
                                    r.tipo.name,
                                    describe_spec(&spec.nomes),
                                    artigo_de(&value)
                                ),
                            ))
                        }
                    }
                }
                let antigo = std::mem::replace(&mut r.valores.borrow_mut()[i], value);
                drop(antigo);
                Ok(())
            }
            Valor::Objeto(o) => match o.setter_chave(key) {
                Some(s) => s(self, value),
                None => Err(falha("G302", format!("'{}' de um {} não pode ser alterado.", name, o.tipo))),
            },
            Valor::Modulo(m) => Err(falha_s(
                "G302",
                format!("Não é possível alterar '{}' do módulo '{}' de fora dele.", name, m.name),
                "Crie uma função no módulo que faça a alteração.",
            )),
            Valor::Mapa(m) => {
                let k = m.m.borrow().achar_campo(name);
                match k {
                    Some(k) => m.por(k, value),
                    None => m.por(Valor::texto(name), value),
                }
            }
            _ => Err(falha(
                "G302",
                format!(
                    "O acesso com '.' (campo '{}') só funciona em mapas e registros, mas o valor é {}.",
                    name,
                    artigo_de(obj)
                ),
            )),
        }
    }
}

/// Última posição de campo vista nesta instrução (conferida pelo nome antes de ser usada).
/// Acrescenta os dígitos de `n` a `s` (o mesmo que `write!(s, "{}", n)`, sem a formatação genérica).
fn escrever_inteiro(s: &mut String, n: i64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    let mut m = n.unsigned_abs();
    loop {
        i -= 1;
        buf[i] = b'0' + (m % 10) as u8;
        m /= 10;
        if m == 0 {
            break;
        }
    }
    if n < 0 {
        s.push('-');
    }
    // SAFETY: só dígitos ASCII.
    s.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..]) });
}

pub fn nova_celula(v: Valor) -> Rc<Celula> {
    let c = Rc::new(Celula { valor: RefCell::new(v) });
    crate::coletor::rastrear_celula(&c);
    c
}

pub fn check_native_arity(f: &Nativa, n: usize) -> Res<()> {
    if n < f.min_args || f.max_args.map_or(false, |m| n > m) {
        let esperado = match f.max_args {
            None => format!("pelo menos {}", f.min_args),
            Some(m) if m == f.min_args => m.to_string(),
            Some(m) => format!("de {} a {}", f.min_args, m),
        };
        return Err(falha_s(
            "G307",
            format!("A função interna '{}' espera {} argumento(s), mas recebeu {}.", f.name, esperado, n),
            format!("Forma de uso: {}", f.signature),
        ));
    }
    Ok(())
}

fn bind_kwargs(c: &Closure, args: Vec<Valor>, names: &[String], values: Vec<Valor>) -> Res<Vec<Valor>> {
    let co = &c.code;
    let params = &co.params;
    let keys: Vec<String> = params.iter().map(|p| canonico(p)).collect();
    if args.len() > params.len() {
        return Err(falha(
            "G307",
            format!("A função '{}' espera no máximo {} argumentos, mas recebeu {} sem nome.", co.name, params.len(), args.len()),
        ));
    }
    let mut bound = args;
    while bound.len() < params.len() {
        bound.push(Valor::SemValor);
    }
    for (name, value) in names.iter().zip(values) {
        let key = canonico(name);
        let i = match keys.iter().position(|k| *k == key) {
            Some(i) => i,
            None => {
                return Err(falha_s(
                    "G307",
                    format!("A função '{}' não tem o parâmetro '{}'.", co.name, name),
                    format!("Parâmetros: {}", params.join(", ")),
                ))
            }
        };
        if !matches!(bound[i], Valor::SemValor) {
            return Err(falha("G307", format!("O parâmetro '{}' recebeu valor duas vezes.", params[i])));
        }
        bound[i] = value;
    }
    for (i, v) in bound.iter().enumerate() {
        if matches!(v, Valor::SemValor) && !co.defaults.get(i).copied().unwrap_or(false) {
            return Err(falha_s(
                "G307",
                format!("Falta o argumento '{}' na chamada de '{}'.", params[i], co.name),
                format!("Forma correta: {}({})", co.name, params.join(", ")),
            ));
        }
    }
    Ok(bound)
}

fn record_field_error(r: &Registro, name: &str) -> Falha {
    let rt = &r.tipo;
    let mut opcoes: Vec<String> = rt.fields.clone();
    for (_, m) in &rt.methods {
        let n = nome_da_funcao(m);
        opcoes.push(n.rsplit('.').next().unwrap_or("").to_string());
    }
    let close = crate::difflib::nome_proximo(name, &opcoes);
    let mut s = match close {
        Some(c) => format!("Você quis dizer '{}'? ", c),
        None => String::new(),
    };
    s.push_str(&format!("Campos de {}: {}", rt.name, rt.fields.join(", ")));
    falha_s("G305", format!("O registro {} não possui o campo '{}'.", rt.name, name), s)
}

/// Método ligado: a função do registro que já sabe quem é `eu`.
fn metodo_de(r: &Rc<Registro>, f: &Valor) -> Valor {
    let mt = Rc::new(Metodo { receptor: Valor::Registro(r.clone()), funcao: f.clone() });
    crate::coletor::rastrear_metodo(&mt);
    Valor::Metodo(mt)
}

/// Marca, no cache de campos, que a posição guardada é a de um método.
const CACHE_METODO: u32 = 1 << 31;

fn module_get(m: &Modulo, name: &str, key: &str) -> Res<Valor> {
    if !m.exporta(key) {
        let opcoes: Vec<String> = m.exports.iter().map(|(_, e)| e.clone()).collect();
        let close = crate::difflib::nome_proximo(name, &opcoes);
        let s = match close {
            Some(c) => format!("Você quis dizer '{}'?", c),
            None => "Nomes que começam com '_' são privados do módulo.".to_string(),
        };
        return Err(falha_s("G305", format!("O módulo '{}' não exporta '{}'.", m.name, name), s));
    }
    match m.globals.obter(key) {
        Some(v) => Ok(v),
        None => Err(falha_s(
            "G301",
            format!("'{}' ainda não tem valor no módulo '{}'.", name, m.name),
            "Isso acontece em importações circulares ou quando o módulo falhou ao carregar.",
        )),
    }
}
