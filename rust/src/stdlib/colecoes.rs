//! Manipulação de listas e mapas.

use super::*;
use crate::ops;
use num_bigint::BigInt;
use num_traits::ToPrimitive;

pub fn registrar(r: &mut Registro) {
    r.f("adicionar", "lista, valor", Some("nulo"), None, "Adiciona o valor ao final da lista.", adicionar);
    r.f("inserir", "lista, posicao, valor", Some("nulo"), Some("inserir(lista, posição, valor)"), "Insere o valor na posição indicada, deslocando os demais elementos para a direita.", inserir);
    r.f("remover", "lista, posicao", None, Some("remover(lista, posição)"), "Remove o elemento da posição indicada e o devolve.", remover);
    r.f("remover_valor", "lista, valor", Some("booleano"), None, "Remove a primeira ocorrência do valor. Devolve verdadeiro se algo foi removido.", remover_valor);
    r.f("ordenar", "lista", Some("lista"), None, "Nova lista com os elementos em ordem crescente (números ou textos). A lista original não muda.", ordenar);
    r.f("ordenar_por", "lista, funcao", Some("lista"), Some("ordenar_por(lista, função_chave)"), "Nova lista ordenada pelo valor que a função devolve para cada elemento.", ordenar_por);
    r.f("copiar", "valor", None, None, "Cópia de uma lista ou mapa (os elementos internos não são copiados).", copiar);
    r.f("intervalo", "inicio, fim, [passo]", Some("lista"), Some("intervalo(início, fim, [passo])"), "Lista com os números de início até fim (inclusive), andando de passo em passo.", intervalo);
    r.f("nova_lista", "tamanho, [valor]", Some("lista"), Some("nova_lista(tamanho, [valor_inicial])"), "Lista com `tamanho` elementos iguais ao valor inicial (nulo se omitido).", nova_lista);
    r.f("mapear", "lista, funcao", Some("lista"), Some("mapear(lista, função)"), "Nova lista com o resultado da função aplicada a cada elemento.", mapear);
    r.f("filtrar", "lista, funcao", Some("lista"), Some("filtrar(lista, função)"), "Nova lista só com os elementos para os quais a função devolve verdadeiro.", filtrar);
    r.f("reduzir", "lista, funcao, inicial", None, Some("reduzir(lista, função, valor_inicial)"), "Combina os elementos: aplica função(acumulado, elemento) do primeiro ao último.", reduzir);
    r.f("algum", "lista, funcao", Some("booleano"), Some("algum(lista, função)"), "Verdadeiro se a função devolver verdadeiro para pelo menos um elemento.", algum);
    r.f("todos", "lista, funcao", Some("booleano"), Some("todos(lista, função)"), "Verdadeiro se a função devolver verdadeiro para todos os elementos.", todos);
    r.f("primeiro", "lista", None, None, "Primeiro elemento da lista.", primeiro);
    r.f("último", "lista", None, None, "Último elemento da lista.", ultimo);
    r.f("contar", "colecao, valor", Some("inteiro"), Some("contar(coleção, valor)"), "Quantas vezes o valor aparece na lista (ou o trecho aparece no texto).", contar);
    r.f("limpar", "colecao", Some("nulo"), Some("limpar(coleção)"), "Remove todos os elementos de uma lista ou mapa.", limpar);
    r.f("vazio", "colecao", Some("booleano"), Some("vazio(coleção)"), "Verdadeiro se a lista, o texto ou o mapa não tiver elementos.", vazio);
    r.f("chaves", "mapa", Some("lista"), None, "Lista com as chaves do mapa, na ordem em que foram inseridas.", chaves);
    r.f("valores", "mapa", Some("lista"), None, "Lista com os valores do mapa.", valores);
    r.f("pares", "mapa", Some("lista"), None, "Lista de pares [chave, valor] do mapa.", pares);
    r.f("obter", "colecao, chave, [padrao]", None, Some("obter(coleção, chave, [padrão])"), "Valor da chave no mapa (ou da posição na lista); devolve o padrão (nulo) se não existir.", obter);
    r.f("remover_chave", "mapa, chave", None, Some("remover_chave(mapa, chave)"), "Remove a chave do mapa e devolve o valor que ela tinha (nulo se não existia).", remover_chave);
}

fn adicionar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("adicionar", 1, &a[0])?;
    l.recebe(&a[1]);
    l.itens.borrow_mut().push(a[1].clone());
    Ok(Valor::Nulo)
}

fn inserir(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("inserir", 1, &a[0])?;
    exige_inteiro("inserir", 2, &a[1])?;
    let n = l.itens.borrow().len();
    let p = a[1].como_bigint().unwrap();
    if p < BigInt::from(1) || p > BigInt::from(n + 1) {
        return Err(erro("G304", format!("Não é possível inserir na posição {}: as posições válidas vão de 1 a {}.", p, n + 1)));
    }
    let i = p.to_usize().unwrap() - 1;
    l.recebe(&a[2]);
    l.itens.borrow_mut().insert(i, a[2].clone());
    Ok(Valor::Nulo)
}

fn remover(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("remover", 1, &a[0])?;
    exige_inteiro("remover", 2, &a[1])?;
    let n = l.itens.borrow().len();
    let i = ops::position(n, &a[1], "lista", false)?;
    Ok(l.itens.borrow_mut().remove(i))
}

fn remover_valor(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("remover_valor", 1, &a[0])?;
    let itens = l.itens.borrow().to_vec();
    for (i, x) in itens.iter().enumerate() {
        if equals(x, &a[1])? {
            let mut v = l.itens.borrow_mut();
            if i < v.len() {
                v.remove(i);
            }
            return Ok(Valor::Bool(true));
        }
    }
    Ok(Valor::Bool(false))
}

fn check_sortable(fname: &str, keys: &[Valor]) -> Res<()> {
    let mut tipos: Vec<String> = Vec::new();
    for k in keys {
        let t = type_name(k).into_owned();
        if !tipos.contains(&t) {
            tipos.push(t);
        }
    }
    let so_numeros = tipos.iter().all(|t| t == "inteiro" || t == "decimal");
    if tipos.is_empty() || so_numeros || (tipos.len() == 1 && tipos[0] == "texto") {
        return Ok(());
    }
    tipos.sort();
    Err(erro(
        "G322",
        format!("A função {}() só ordena listas só de números ou só de textos, mas encontrou: {}.", fname, tipos.join(" e ")),
    ))
}

/// a < b para valores ordenáveis (números entre si, textos entre si).
pub fn menor(a: &Valor, b: &Valor) -> bool {
    match (a, b) {
        (Valor::Texto(x), Valor::Texto(y)) => x.s < y.s,
        _ => ops::comparar_numeros(a, b) == Some(std::cmp::Ordering::Less),
    }
}

/// Ordenação estável que só usa "menor que" (como a do Python): nunca falha, mesmo com
/// comparações inconsistentes (NaN).
pub fn ordenar_estavel<T: Clone>(v: &mut Vec<T>, lt: &dyn Fn(&T, &T) -> bool) {
    let n = v.len();
    if n < 2 {
        return;
    }
    // inserção binária para listas pequenas
    if n <= 32 {
        for i in 1..n {
            let x = v[i].clone();
            let (mut lo, mut hi) = (0, i);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if lt(&x, &v[mid]) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            let item = v.remove(i);
            v.insert(lo, item);
        }
        return;
    }
    let meio = n / 2;
    let mut dir = v.split_off(meio);
    ordenar_estavel(v, lt);
    ordenar_estavel(&mut dir, lt);
    let esq = std::mem::take(v);
    let mut out = Vec::with_capacity(n);
    let (mut i, mut j) = (0, 0);
    while i < esq.len() && j < dir.len() {
        if lt(&dir[j], &esq[i]) {
            out.push(dir[j].clone());
            j += 1;
        } else {
            out.push(esq[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&esq[i..]);
    out.extend_from_slice(&dir[j..]);
    *v = out;
}

fn ordenar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("ordenar", 1, &a[0])?;
    // listas compactas de números: ordena os números soltos (mesmo resultado)
    match &**l.itens.borrow() {
        crate::valores::Vetor::Inteiros(v) => {
            let mut v = v.clone();
            v.sort_unstable();
            return Ok(Valor::lista_de(crate::valores::Vetor::Inteiros(v)));
        }
        crate::valores::Vetor::Decimais(v) => {
            let mut v = v.clone();
            ordenar_estavel(&mut v, &|x: &f64, y: &f64| x < y);
            return Ok(Valor::lista_de(crate::valores::Vetor::Decimais(v)));
        }
        _ => {}
    }
    let mut itens = l.itens.borrow().to_vec();
    check_sortable("ordenar", &itens)?;
    ordenar_estavel(&mut itens, &menor);
    Ok(Valor::lista(itens))
}

fn ordenar_por(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("ordenar_por", 1, &a[0])?;
    exige_funcao("ordenar_por", 2, &a[1])?;
    let itens = l.itens.borrow().to_vec();
    let mut chaves = Vec::with_capacity(itens.len());
    for x in &itens {
        chaves.push(vm.call_value(&a[1], vec![x.clone()])?);
    }
    check_sortable("ordenar_por", &chaves)?;
    let mut ordem: Vec<usize> = (0..itens.len()).collect();
    ordenar_estavel(&mut ordem, &|i: &usize, j: &usize| menor(&chaves[*i], &chaves[*j]));
    Ok(Valor::lista(ordem.into_iter().map(|i| itens[i].clone()).collect()))
}

pub fn copia_rasa(v: &Valor) -> Valor {
    match v {
        Valor::Lista(l) => Valor::lista_de((**l.itens.borrow()).clone()),
        Valor::Mapa(m) => Valor::mapa(m.m.borrow().copia()),
        _ => v.clone(),
    }
}

fn copiar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    Ok(copia_rasa(&a[0]))
}

/// Todos os valores de um iterador de faixa (para intervalo()).
pub fn coletar_faixa(it: Valor) -> Res<Vec<Valor>> {
    let mut out = Vec::new();
    if let Valor::Iter(mut it) = it {
        loop {
            match ops::proximo(&mut it)? {
                ops::Proximo::Um(v) => out.push(v),
                ops::Proximo::Dois(..) => {}
                ops::Proximo::Fim => break,
            }
            if out.len() > 200_000_000 {
                return Err(erro("G320", "Memória insuficiente para continuar a execução."));
            }
        }
    }
    Ok(out)
}

fn intervalo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let it = ops::make_range(&a[0], &a[1], opt_nulo(a, 2))?;
    Ok(Valor::lista(coletar_faixa(it)?))
}

fn nova_lista(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige_inteiro("nova_lista", 1, &a[0])?;
    let n = a[0].como_bigint().unwrap();
    if n < BigInt::from(0) {
        return Err(erro("G322", "O tamanho de uma lista não pode ser negativo."));
    }
    let n = match n.to_usize() {
        Some(n) if n <= 500_000_000 => n,
        _ => return Err(erro("G320", "Memória insuficiente para continuar a execução.")),
    };
    let valor = a.get(1).cloned().unwrap_or(Valor::Nulo);
    let itens = match &valor {
        Valor::Lista(_) | Valor::Mapa(_) => crate::valores::Vetor::de_valores((0..n).map(|_| copia_rasa(&valor)).collect()),
        // números e booleanos: lista compacta
        _ => crate::valores::Vetor::repetido(n, &valor),
    };
    Ok(Valor::lista_de(itens))
}

fn mapear(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("mapear", 1, &a[0])?;
    exige_funcao("mapear", 2, &a[1])?;
    let itens = l.itens.borrow().to_vec();
    let mut out = Vec::with_capacity(itens.len());
    for x in itens {
        out.push(vm.call_value(&a[1], vec![x])?);
    }
    Ok(Valor::lista(out))
}

fn filtrar(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("filtrar", 1, &a[0])?;
    exige_funcao("filtrar", 2, &a[1])?;
    let itens = l.itens.borrow().to_vec();
    let mut out = Vec::new();
    for x in itens {
        let r = vm.call_value(&a[1], vec![x.clone()])?;
        if ops::require_bool(&r, "O resultado da função passada para filtrar()")? {
            out.push(x);
        }
    }
    Ok(Valor::lista(out))
}

fn reduzir(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("reduzir", 1, &a[0])?;
    exige_funcao("reduzir", 2, &a[1])?;
    let itens = l.itens.borrow().to_vec();
    let mut acc = a[2].clone();
    for x in itens {
        acc = vm.call_value(&a[1], vec![acc, x])?;
    }
    Ok(acc)
}

fn algum(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("algum", 1, &a[0])?;
    exige_funcao("algum", 2, &a[1])?;
    let itens = l.itens.borrow().to_vec();
    for x in itens {
        let r = vm.call_value(&a[1], vec![x])?;
        if ops::require_bool(&r, "O resultado da função passada para algum()")? {
            return Ok(Valor::Bool(true));
        }
    }
    Ok(Valor::Bool(false))
}

fn todos(vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("todos", 1, &a[0])?;
    exige_funcao("todos", 2, &a[1])?;
    let itens = l.itens.borrow().to_vec();
    for x in itens {
        let r = vm.call_value(&a[1], vec![x])?;
        if !ops::require_bool(&r, "O resultado da função passada para todos()")? {
            return Ok(Valor::Bool(false));
        }
    }
    Ok(Valor::Bool(true))
}

fn primeiro(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("primeiro", 1, &a[0])?;
    let itens = l.itens.borrow();
    match itens.first() {
        Some(v) => Ok(v.clone()),
        None => Err(erro("G304", "A lista está vazia: não há primeiro elemento.")),
    }
}

fn ultimo(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let l = exige_lista("último", 1, &a[0])?;
    let itens = l.itens.borrow();
    match itens.last() {
        Some(v) => Ok(v.clone()),
        None => Err(erro("G304", "A lista está vazia: não há último elemento.")),
    }
}

fn contar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    match &a[0] {
        Valor::Lista(l) => {
            let itens = l.itens.borrow().to_vec();
            let mut n = 0i64;
            for x in &itens {
                if equals(x, &a[1])? {
                    n += 1;
                }
            }
            Ok(Valor::Int(n))
        }
        Valor::Texto(t) => {
            exige("contar", 2, &a[1], &["texto"])?;
            let v = a[1].como_texto().unwrap();
            if v.is_empty() {
                return Err(erro("G322", "A função contar() não aceita um texto vazio como trecho procurado."));
            }
            Ok(Valor::Int(t.s.matches(v).count() as i64))
        }
        v => Err(erro("G322", format!("A função contar() espera uma lista ou um texto, mas recebeu {}.", artigo_de(v)))),
    }
}

fn limpar(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige("limpar", 1, &a[0], &["lista", "mapa"])?;
    match &a[0] {
        Valor::Lista(l) => {
            let antigos = std::mem::take(&mut *l.itens.borrow_mut());
            drop(antigos);
        }
        Valor::Mapa(m) => {
            let antigo = std::mem::take(&mut *m.m.borrow_mut());
            drop(antigo);
        }
        _ => {}
    }
    Ok(Valor::Nulo)
}

fn vazio(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    exige("vazio", 1, &a[0], &["lista", "texto", "mapa"])?;
    Ok(Valor::Bool(match &a[0] {
        Valor::Lista(l) => l.itens.borrow().is_empty(),
        Valor::Texto(t) => t.n == 0,
        Valor::Mapa(m) => m.len() == 0,
        _ => false,
    }))
}

fn chaves(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let m = exige_mapa("chaves", 1, &a[0])?;
    let c = m.m.borrow().chaves();
    Ok(Valor::lista(c))
}

fn valores(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let m = exige_mapa("valores", 1, &a[0])?;
    let c = m.m.borrow().valores();
    Ok(Valor::lista(c))
}

fn pares(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let m = exige_mapa("pares", 1, &a[0])?;
    let itens = m.m.borrow().itens();
    Ok(Valor::lista(itens.into_iter().map(|(k, v)| Valor::lista(vec![k, v])).collect()))
}

fn obter(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let padrao = a.get(2).cloned().unwrap_or(Valor::Nulo);
    match &a[0] {
        Valor::Mapa(m) => Ok(m.obter(&a[1]).unwrap_or(padrao)),
        Valor::Lista(l) => {
            let itens = l.itens.borrow();
            let n = itens.len() as i64;
            if let Valor::Int(k) = &a[1] {
                let k = *k;
                if k != 0 && -n <= k && k <= n {
                    let i = if k > 0 { k - 1 } else { n + k };
                    return Ok(itens.get(i as usize).unwrap_or(Valor::Nulo));
                }
            }
            Ok(padrao)
        }
        v => Err(erro("G322", format!("A função obter() espera um mapa ou uma lista, mas recebeu {}.", artigo_de(v)))),
    }
}

fn remover_chave(_vm: &mut Vm, a: &[Valor]) -> Res<Valor> {
    let m = exige_mapa("remover_chave", 1, &a[0])?;
    let v = m.m.borrow_mut().remover(&a[1]);
    Ok(v.unwrap_or(Valor::Nulo))
}
