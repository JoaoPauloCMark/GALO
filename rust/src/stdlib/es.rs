//! Entrada e saída no terminal, e interação com o sistema.

use super::*;
use crate::ops;

pub fn registrar(r: &mut Registro) {
    r.f("leia", "[mensagem]", Some("texto ou nulo"), Some("leia([mensagem])"), "Lê uma linha digitada no terminal e devolve o texto (sem a quebra de linha).\nSe a mensagem for informada, ela é mostrada antes da leitura.\nDevolve nulo quando não há mais entrada disponível.", leia);
    r.f("escreva", "valores...", Some("nulo"), Some("escreva(valores...)"), "Escreve os valores separados por espaço, sem pular de linha.", escreva);
}

pub fn registrar_sistema(r: &mut Registro) {
    r.f("argumentos", "", Some("lista"), None, "Lista com os argumentos passados ao programa na linha de comando\n(por exemplo: galo executar programa.galo um dois).", argumentos);
    r.f("sair", "[codigo]", Some("nulo"), Some("sair([código])"), "Encerra o programa imediatamente com o código de saída indicado (0 = sucesso).", sair);
    r.f("variável_ambiente", "nome, [padrao]", None, Some("variável_ambiente(nome, [padrão])"), "Valor (texto) de uma variável de ambiente do sistema, ou o padrão (nulo) se ela não existir.\nÚtil para configurar porta, senhas e caminhos sem alterar o código.", variavel_ambiente);
    r.f("afirmar", "condicao, [mensagem]", Some("nulo"), Some("afirmar(condição, [mensagem])"), "Verifica uma condição (útil em testes): se ela for falsa, interrompe com o erro G329 e a mensagem.", afirmar);
}

fn leia(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let prompt = match opt_nulo(a, 0) {
        None => String::new(),
        Some(m) => display(m)?,
    };
    Ok(match vm.read_line(&prompt) {
        Some(l) => Valor::texto(l),
        None => Valor::Nulo,
    })
}

fn escreva(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let mut partes = Vec::with_capacity(a.len());
    for v in a {
        partes.push(display(v)?);
    }
    vm.write(&partes.join(" "));
    Ok(Valor::Nulo)
}

fn argumentos(vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
    Ok(Valor::lista(vm.program_args.iter().map(|s| Valor::texto(s.clone())).collect()))
}

fn sair(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let codigo = a.first().cloned().unwrap_or(Valor::Int(0));
    exige_inteiro("sair", 1, &codigo)?;
    Err(Falha::Saida(inteiro_i64(&codigo).clamp(i32::MIN as i64, i32::MAX as i64) as i32))
}

fn variavel_ambiente(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let nome = exige_texto("variável_ambiente", 1, &a[0])?;
    let padrao = a.get(1).cloned().unwrap_or(Valor::Nulo);
    if nome.s.is_empty() || nome.s.contains('=') || nome.s.contains('\0') {
        return Ok(padrao);
    }
    match std::env::var_os(nome.s.as_str()) {
        Some(v) => Ok(Valor::texto(v.to_string_lossy().into_owned())),
        None => Ok(padrao),
    }
}

fn afirmar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    if !ops::require_bool(&a[0], "A condição de afirmar()")? {
        let msg = match a.get(1) {
            Some(m) => display(m)?,
            None => "a condição é falsa".to_string(),
        };
        return Err(erro("G329", format!("Verificação falhou: {}.", msg)));
    }
    Ok(Valor::Nulo)
}
