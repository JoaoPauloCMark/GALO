//! Funções que só existem quando o programa GALO roda no navegador (galo.js).
//!
//! Aqui elas existem apenas para que o compilador conheça seus nomes e quantidades de
//! argumentos; chamá-las fora do navegador gera o erro G327.

use super::*;

fn so_no_navegador(nome: &str) -> Falha {
    erro_s(
        "G327",
        format!("A função {}() só está disponível quando o programa roda no navegador.", nome),
        "Compile o programa e carregue-o em uma página com galo.js (veja docs/full-stack.md).",
    )
}

macro_rules! stub {
    ($f:ident, $nome:expr) => {
        fn $f(_vm: &mut Vm, _a: &[Valor]) -> Res<Valor> {
            Err(so_no_navegador($nome))
        }
    };
}

stub!(elemento, "elemento");
stub!(elementos, "elementos");
stub!(criar_elemento, "criar_elemento");
stub!(depois, "depois");
stub!(a_cada, "a_cada");
stub!(cancelar_temporizador, "cancelar_temporizador");
stub!(armazenar, "armazenar");
stub!(recuperar, "recuperar");
stub!(esquecer, "esquecer");
stub!(alerta, "alerta");
stub!(confirmar, "confirmar");
stub!(navegar, "navegar");
stub!(endereco_atual, "endereço_atual");
stub!(copiar_texto, "copiar_texto");

pub fn registrar(r: &mut Registro) {
    r.f("elemento", "seletor", None, Some("elemento(seletor)"), "Primeiro elemento da página que corresponde ao seletor CSS (\"#id\", \".classe\", \"tag\"), ou nulo.\nElementos têm: texto, html, valor, marcado, ao(evento, função), adicionar(filho), remover(), limpar(),\natributo(nome), definir_atributo(nome, valor), adicionar_classe, remover_classe, alternar_classe,\nprocurar(seletor), focar() e estilo(propriedade, valor). Só no navegador.", elemento);
    r.f("elementos", "seletor", Some("lista"), Some("elementos(seletor)"), "Lista com todos os elementos da página que correspondem ao seletor CSS. Só no navegador.", elementos);
    r.f("criar_elemento", "etiqueta, [texto]", None, Some("criar_elemento(etiqueta, [texto])"), "Cria um novo elemento HTML (por exemplo \"li\"), opcionalmente com um texto. Só no navegador.", criar_elemento);
    r.f("depois", "ms, funcao", Some("inteiro"), Some("depois(milissegundos, função)"), "Executa a função uma vez, depois do tempo indicado. Devolve um identificador. Só no navegador.", depois);
    r.f("a_cada", "ms, funcao", Some("inteiro"), Some("a_cada(milissegundos, função)"), "Executa a função repetidamente, a cada intervalo. Devolve um identificador. Só no navegador.", a_cada);
    r.f("cancelar_temporizador", "ident", Some("nulo"), Some("cancelar_temporizador(identificador)"), "Cancela um temporizador criado por depois() ou a_cada(). Só no navegador.", cancelar_temporizador);
    r.f("armazenar", "chave, valor", Some("nulo"), Some("armazenar(chave, valor)"), "Guarda um valor no navegador (localStorage); ele continua lá depois de recarregar a página.", armazenar);
    r.f("recuperar", "chave, [padrao]", None, Some("recuperar(chave, [padrão])"), "Lê um valor guardado com armazenar(), ou o padrão (nulo) se não existir. Só no navegador.", recuperar);
    r.f("esquecer", "chave", Some("nulo"), Some("esquecer(chave)"), "Apaga um valor guardado com armazenar(). Só no navegador.", esquecer);
    r.f("alerta", "mensagem", Some("nulo"), Some("alerta(mensagem)"), "Mostra uma caixa de mensagem no navegador.", alerta);
    r.f("confirmar", "mensagem", Some("booleano"), Some("confirmar(mensagem)"), "Pergunta sim/não ao usuário do navegador; devolve verdadeiro se ele confirmar.", confirmar);
    r.f("navegar", "endereco", Some("nulo"), Some("navegar(endereço)"), "Leva o navegador para outro endereço.", navegar);
    r.f("endereço_atual", "", Some("texto"), Some("endereço_atual()"), "Endereço (URL) da página atual no navegador.", endereco_atual);
    r.f("copiar_texto", "texto", Some("booleano"), Some("copiar_texto(texto)"), "Copia o texto para a área de transferência (como Ctrl+C), por exemplo num botão\n\"copiar\". Devolve verdadeiro se o navegador aceitou copiar. Só no navegador.", copiar_texto);
}
