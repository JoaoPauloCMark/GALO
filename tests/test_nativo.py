"""Equivalência entre a implementação nativa (rust/, o executável `galo`) e a de referência (Python).

A GALO nativa precisa produzir exatamente o mesmo bytecode, os mesmos erros e avisos (código,
mensagem, posição, sugestão) e a mesma saída na execução. Estes testes comparam as duas em:
  * todos os programas .galo do repositório;
  * milhares de programas gerados aleatoriamente (com sementes fixas), válidos e inválidos;
  * expressões aritméticas e funções matemáticas aleatórias (mesmos bits nos resultados);
  * bytecode corrompido (o verificador aceita e recusa os mesmos arquivos).

O executável é procurado em rust/target/release/galo (ou na variável GALO_RUST). Se ele não
existir, os testes são pulados — a não ser com GALO_IMPL=rust, quando ele é obrigatório.
"""

import base64
import glob
import json
import os
import random
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

from auxiliar import EXEMPLOS, GALO_RUST, IMPL, RAIZ
from galo import BYTECODE_VERSION
from galo.compiler import compile_source
from galo.compiler.bytecode import MAGIC, dump_module, load_module
from galo.errors import CompilationError, GaloBytecodeError
from test_robustez import PEDACOS, chamadas_matematicas_aleatorias, expressoes_aleatorias, fontes_de_exemplo

DISPONIVEL = os.path.isfile(GALO_RUST)
if IMPL == "rust" and not DISPONIVEL:
    raise RuntimeError(f"GALO_IMPL=rust, mas o executável nativo não existe: {GALO_RUST}")


def _diag(e) -> dict:
    return {"code": e.code, "message": e.message, "line": e.line, "col": e.col, "length": e.length,
            "suggestion": e.suggestion, "file": e.file, "tipo": e.kind, "incomplete": bool(e.incomplete)}


def _diag_json(e: dict) -> dict:
    return {k: e.get(k) for k in ("code", "message", "line", "col", "length", "suggestion", "file", "tipo", "incomplete")}


def compilar_python(fonte: str) -> dict | None:
    """Resultado da implementação de referência (None se ela estourar a recursão)."""
    try:
        r = compile_source(fonte, "fuzz.galo", base_dir=os.getcwd())
    except CompilationError as exc:
        return {"compilou": False, "erros": [_diag(e) for e in exc.errors], "avisos": [_diag(w) for w in exc.warnings]}
    except RecursionError:
        return None
    return {"compilou": True, "avisos": [_diag(w) for w in r.warnings], "bytecode": dump_module(r.module)}


def compilar_rust(fontes: list[str], executar: bool = False) -> list[dict]:
    with tempfile.TemporaryDirectory() as pasta:
        arq = os.path.join(pasta, "lote.jsonl")
        with open(arq, "w", encoding="utf-8") as f:
            for fonte in fontes:
                f.write(json.dumps(fonte) + "\n")
        cmd = [GALO_RUST, "__teste-lote", arq] + (["--executar"] if executar else [])
        r = subprocess.run(cmd, capture_output=True, timeout=600)
    assert r.returncode == 0, r.stderr.decode("utf-8", "replace")
    linhas = r.stdout.decode("utf-8").splitlines()
    assert len(linhas) == len(fontes), (len(linhas), len(fontes))
    return [json.loads(x) for x in linhas]


@unittest.skipUnless(DISPONIVEL, "o executável nativo (rust/target/release/galo) não foi compilado")
class TestCompiladorNativoIgual(unittest.TestCase):
    def comparar(self, fontes: list[str], descricao: str) -> None:
        nativos = compilar_rust(fontes)
        diferencas = []
        for i, (fonte, nat) in enumerate(zip(fontes, nativos)):
            self.assertNotIn("panico", nat, f"o compilador nativo entrou em pânico ({descricao} {i}):\n{fonte[:600]}")
            ref = compilar_python(fonte)
            if ref is None:
                continue  # a referência estourou a recursão (aninhamento absurdo)
            if ref["compilou"] != nat["compilou"]:
                diferencas.append((i, "compilou", ref["compilou"], nat["compilou"], fonte))
                continue
            if ref["compilou"]:
                if base64.b64decode(nat["bytecode"]) != ref["bytecode"]:
                    diferencas.append((i, "bytecode", None, None, fonte))
            else:
                erros = [_diag_json(e) for e in nat["erros"]]
                if erros != ref["erros"]:
                    diferencas.append((i, "erros", ref["erros"], erros, fonte))
                    continue
            avisos = [_diag_json(e) for e in nat["avisos"]]
            if avisos != ref["avisos"]:
                diferencas.append((i, "avisos", ref["avisos"], avisos, fonte))
        if diferencas:
            i, campo, ref, nat, fonte = diferencas[0]
            self.fail(f"{len(diferencas)} diferença(s) em {descricao}; a primeira (caso {i}, {campo}):\n"
                      f"referência: {ref}\nnativa:     {nat}\n--- fonte ---\n{fonte[:800]}")

    def test_programas_do_repositorio(self):
        caminhos = sorted(c for c in glob.glob(os.path.join(RAIZ, "**", "*.galo"), recursive=True)
                          if os.sep + "rust" + os.sep not in c)
        fontes = []
        for c in caminhos:
            with open(c, encoding="utf-8") as f:
                fontes.append(f.read())
        self.assertGreater(len(fontes), 40)
        self.comparar(fontes, "programas do repositório")

    def test_ast_igual(self):
        """`galo ast` (a árvore sintática mostrada ao usuário) é a mesma nas duas implementações."""
        caminhos = sorted(c for c in glob.glob(os.path.join(RAIZ, "**", "*.galo"), recursive=True)
                          if os.sep + "rust" + os.sep not in c)
        # texto em UTF-8, com as quebras de linha normalizadas (no Windows o Python escreve \r\n)
        env = dict(os.environ, PYTHONPATH=RAIZ, GALO_SEM_COR="1", PYTHONIOENCODING="utf-8")
        diferentes = []
        for c in caminhos:
            ref = subprocess.run([sys.executable, "-m", "galo", "ast", c], capture_output=True, env=env, timeout=120,
                                 text=True, encoding="utf-8")
            nat = subprocess.run([GALO_RUST, "ast", c], capture_output=True, env=env, timeout=120,
                                 text=True, encoding="utf-8")
            if (ref.returncode, ref.stdout, ref.stderr) != (nat.returncode, nat.stdout, nat.stderr):
                diferentes.append(os.path.relpath(c, RAIZ))
        self.assertEqual(diferentes, [])

    def test_programas_mutilados(self):
        rnd = random.Random(2026)
        base = fontes_de_exemplo()
        fontes = []
        for _ in range(2500):
            fonte = rnd.choice(base)
            mutacao = rnd.randrange(6)
            p = rnd.randrange(len(fonte) + 1)
            if mutacao == 0:
                fonte = fonte[:p] + fonte[p + rnd.randint(1, 8):]
            elif mutacao == 1:
                fonte = fonte[:p] + rnd.choice(PEDACOS) + fonte[p:]
            elif mutacao == 2:
                fonte = fonte[:p]
            elif mutacao == 3:
                linhas = fonte.split("\n")
                j = rnd.randrange(len(linhas))
                linhas.insert(j, linhas[rnd.randrange(len(linhas))])
                fonte = "\n".join(linhas)
            elif mutacao == 4:
                linhas = fonte.split("\n")
                rnd.shuffle(linhas)
                fonte = "\n".join(linhas[: rnd.randint(1, len(linhas))])
            else:
                fonte = fonte.replace(rnd.choice(["fim", "então", "faça", "(", ")", "\"", ",", "como"]), "", 1)
            fontes.append(fonte)
        self.comparar(fontes, "programas mutilados")

    def test_sequencias_de_pedacos(self):
        rnd = random.Random(7)
        fontes = [" ".join(rnd.choice(PEDACOS) for _ in range(rnd.randint(1, 40))) for _ in range(2500)]
        self.comparar(fontes, "sequências de pedaços")

    def test_bytes_aleatorios(self):
        rnd = random.Random(11)
        fontes = [bytes(rnd.randrange(256) for _ in range(rnd.randint(1, 200))).decode("utf-8", "replace")
                  for _ in range(500)]
        self.comparar(fontes, "bytes aleatórios")


@unittest.skipUnless(DISPONIVEL, "o executável nativo (rust/target/release/galo) não foi compilado")
class TestMaquinaNativaIgual(unittest.TestCase):
    """A mesma saída, bit a bit, nas duas máquinas virtuais."""

    def executar_nas_duas(self, fonte: str) -> tuple[list[str], list[str]]:
        with tempfile.TemporaryDirectory() as pasta:
            programa = os.path.join(pasta, "programa.galo")
            with open(programa, "w", encoding="utf-8") as f:
                f.write(fonte)
            # UTF-8 nas duas (sem isso, no Windows a referência escreve na codificação do console)
            env = dict(os.environ, PYTHONPATH=RAIZ, GALO_SEM_COR="1", PYTHONIOENCODING="utf-8")
            py = subprocess.run([sys.executable, "-m", "galo", "executar", programa], capture_output=True, env=env,
                                text=True, encoding="utf-8", timeout=600)
            rs = subprocess.run([GALO_RUST, "executar", programa], capture_output=True, env=env, text=True,
                                encoding="utf-8", timeout=600)
        self.assertEqual((py.returncode, py.stderr), (rs.returncode, rs.stderr))
        return py.stdout.splitlines(), rs.stdout.splitlines()

    def assertIguais(self, py, rs):
        self.assertEqual(len(py), len(rs))
        diferencas = [(p, r) for p, r in zip(py, rs) if p != r]
        self.assertEqual(diferencas[:10], [], f"{len(diferencas)} linhas diferentes (referência, nativa)")

    def test_expressoes_aritmeticas_aleatorias(self):
        for semente in (42, 7, 2026):
            with self.subTest(semente=semente):
                rnd = random.Random(semente)
                linhas = ["função avaliar(f)", "    tente", "        defina v como f()",
                          '        retorne "{tipo(v)} {v} {formatar(v, 3)} {arredondar(v)}"',
                          "    capture erro", '        retorne "erro {erro.código}"', "    fim", "fim"]
                for i, e in enumerate(expressoes_aleatorias(rnd, 600)):
                    linhas.append(f"mostre {i}, avaliar(função() retorne {e} fim)")
                linhas.append("mostre 1 / 3 * 3, 2 ^ 0.5 * 2 ^ 0.5, 0.1 * 3, 1e22, 1e21, 123456789.123456789, -1e-7, 5e-324")
                py, rs = self.executar_nas_duas("\n".join(linhas) + "\n")
                self.assertIguais(py, rs)
                self.assertTrue(any("erro G303" in x for x in py))

    def test_funcoes_matematicas_aleatorias(self):
        for semente in (99, 2027):
            with self.subTest(semente=semente):
                rnd = random.Random(semente)
                linhas = ["função f(g)", "    tente", "        defina v como g()", '        retorne "{v}"',
                          "    capture erro", '        retorne "erro {erro.código}"', "    fim", "fim"]
                for i, chamada in enumerate(chamadas_matematicas_aleatorias(rnd, 1200)):
                    linhas.append(f"mostre {i}, f(função() retorne {chamada} fim)")
                linhas += ["semente_aleatória(" + str(semente) + ")", "defina xs como []",
                           "para i de 1 até 300 faça", "    adicionar(xs, aleatório())",
                           "    adicionar(xs, aleatório_entre(-5, 5))", "    adicionar(xs, aleatório_entre(0, 10 ^ 40))",
                           "fim", "mostre xs"]
                py, rs = self.executar_nas_duas("\n".join(linhas) + "\n")
                self.assertIguais(py, rs)

    def test_operacoes_entre_todos_os_tipos(self):
        valores = ['0', '1', '2.5', '"a"', 'verdadeiro', 'nulo', '[1]', '{"k": 1}', 'tamanho', 'função() fim', 'R(1)',
                   '10 ^ 30', '-0.0', '1e308', '"10"', '[]', '{}']
        ops = ["+", "-", "*", "/", "//", "%", "^", "==", "!=", "<", "<=", ">", ">=", "em", "e", "ou"]
        linhas = ['registro R(a)', "defina vals como [" + ", ".join(valores) + "]"]
        for op in ops:
            linhas += ["para cada a em vals faça", "    para cada b em vals faça", "        tente",
                       f"            mostre a {op} b", "        capture erro",
                       "            mostre erro.código, erro.mensagem", "        fim", "    fim", "fim"]
        for un in ("-", "não "):
            linhas += ["para cada a em vals faça", "    tente", f"        mostre {un}a", "    capture erro",
                       "        mostre erro.código, erro.mensagem", "    fim", "fim"]
        linhas += ["para cada a em vals faça", "    para cada b em vals faça", "        tente",
                   "            mostre a[b]", "        capture erro", "            mostre erro.código, erro.mensagem",
                   "        fim", "    fim", "fim"]
        py, rs = self.executar_nas_duas("\n".join(linhas) + "\n")
        self.assertIguais(py, rs)

    def test_funcoes_internas_com_argumentos_variados(self):
        """Cada função interna chamada com valores de todos os tipos: mesmo resultado ou mesmo erro."""
        from galo.stdlib import BUILTINS

        pular = {"leia", "espere", "sair", "tempo", "agora", "data_atual", "hora_atual", "data_hora_iso",
                 "aleatório", "aleatório_entre", "token_aleatório", "uuid", "hash_senha", "requisitar", "buscar",
                 "criar_servidor", "abrir_banco", "escrever_arquivo", "anexar_arquivo", "apagar_arquivo",
                 "listar_arquivos", "ler_arquivo", "ler_linhas", "arquivo_existe", "renderizar", "compilar_programa",
                 "semente_aleatória", "variável_ambiente", "argumentos"}
        args = ['0', '3', '-2', '2.5', '"abc"', '"3,5"', '"x {1}"', 'verdadeiro', 'nulo', '[3, 1, 2]', '["b", "a"]',
                '{"a": 1}', '10 ^ 20', 'função(x) retorne x fim']
        linhas = ["função f(g)", "    tente", "        retorne texto(g())", "    capture erro",
                  '        retorne "erro {erro.código}: {erro.mensagem}"', "    fim", "fim"]
        for nf in BUILTINS.values():
            if nf.name in pular:
                continue
            for n in range(0, min(3, (nf.max_args if nf.max_args is not None else 3)) + 1):
                for combo in ([args[(i * 5 + n * 3 + k) % len(args)] for k in range(n)] for i in range(4)):
                    linhas.append(f"mostre \"{nf.name}\", f(função() retorne {nf.name}({', '.join(combo)}) fim)")
        py, rs = self.executar_nas_duas("\n".join(linhas) + "\n")
        self.assertIguais(py, rs)

    def test_exemplos_com_saida_esperada(self):
        esperado = os.path.join(RAIZ, "tests", "esperado")
        for nome in sorted(n[:-6] for n in os.listdir(esperado) if n.endswith(".saida")):
            with self.subTest(programa=nome):
                entrada_path = os.path.join(esperado, nome + ".entrada")
                entrada = ""
                if os.path.exists(entrada_path):
                    with open(entrada_path, encoding="utf-8") as f:
                        entrada = f.read()
                r = subprocess.run([GALO_RUST, "executar", os.path.join(EXEMPLOS, nome + ".galo")], input=entrada,
                                   capture_output=True, text=True, encoding="utf-8", timeout=120,
                                   env=dict(os.environ, GALO_SEM_COR="1"))
                self.assertEqual(r.returncode, 0, r.stderr)
                with open(os.path.join(esperado, nome + ".saida"), encoding="utf-8") as f:
                    self.assertEqual(r.stdout, f.read())

    def test_conformidade_com_e_sem_jit(self):
        """Os programas de tests/conformidade dão a mesma saída na referência e na nativa, com o
        código compilado (JIT) desligado e forçado (GALO_JIT=sempre: compila tudo na primeira
        chamada ou volta de laço, então todo caminho passa pelo código compilado)."""
        pasta = os.path.join(RAIZ, "tests", "conformidade")
        env_py = dict(os.environ, GALO_SEM_COR="1", PYTHONIOENCODING="utf-8")
        env_py["PYTHONPATH"] = RAIZ + os.pathsep + env_py.get("PYTHONPATH", "")
        for arq in sorted(glob.glob(os.path.join(pasta, "*.galo"))):
            ref = subprocess.run([sys.executable, "-m", "galo", "executar", arq], capture_output=True, text=True,
                                 encoding="utf-8", cwd=RAIZ, env=env_py, timeout=600)
            for modo in ("0", "sempre"):
                with self.subTest(programa=os.path.basename(arq), jit=modo):
                    nat = subprocess.run([GALO_RUST, "executar", arq], capture_output=True, text=True,
                                         encoding="utf-8", cwd=RAIZ, timeout=120,
                                         env=dict(os.environ, GALO_SEM_COR="1", GALO_JIT=modo))
                    self.assertEqual((nat.returncode, nat.stdout), (ref.returncode, ref.stdout), nat.stderr[-2000:])


@unittest.skipUnless(DISPONIVEL, "o executável nativo (rust/target/release/galo) não foi compilado")
class TestBytecodeNativo(unittest.TestCase):
    def test_corrompido_aceito_e_recusado_igual(self):
        """Corrompe o conteúdo e recalcula o CRC: as duas implementações aceitam e recusam os mesmos arquivos."""
        rnd = random.Random(5)
        modulos = []
        for nome in ("fatorial", "closures", "erros", "brainfuck"):
            with open(os.path.join(EXEMPLOS, nome + ".galo"), encoding="utf-8") as f:
                modulos.append(dump_module(compile_source(f.read(), nome + ".galo").module))
        diferencas = 0
        with tempfile.TemporaryDirectory() as pasta:
            for i in range(300):
                dados = bytearray(rnd.choice(modulos))
                conteudo = dados[len(MAGIC) + 2:-4]
                for _ in range(rnd.randint(1, 4)):
                    if rnd.random() < 0.8:
                        conteudo[rnd.randrange(len(conteudo))] = rnd.randrange(256)
                    else:
                        corte = rnd.randrange(len(conteudo))
                        del conteudo[corte:corte + rnd.randint(1, 10)]
                arquivo = (MAGIC + struct.pack("<H", BYTECODE_VERSION) + bytes(conteudo)
                           + struct.pack("<I", zlib.crc32(bytes(conteudo))))
                try:
                    load_module(arquivo)
                    aceito = True
                except GaloBytecodeError:
                    aceito = False
                caminho = os.path.join(pasta, f"c{i}.galoc")
                with open(caminho, "wb") as f:
                    f.write(arquivo)
                r = subprocess.run([GALO_RUST, "desmontar", caminho], capture_output=True, timeout=60)
                self.assertIn(r.returncode, (0, 3), r.stderr.decode("utf-8", "replace"))
                if (r.returncode == 0) != aceito:
                    diferencas += 1
        self.assertEqual(diferencas, 0)


    def _rodar_galoc(self, pasta, nome, modulo, timeout=10):
        caminho = os.path.join(pasta, nome)
        with open(caminho, "wb") as f:
            f.write(dump_module(modulo))
        try:
            return subprocess.run([GALO_RUST, "rodar", caminho], capture_output=True, timeout=timeout,
                                  stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            return None  # laço infinito criado pela mutação: aceitável, o que importa é não derrubar

    def test_pilha_desequilibrada_recusada(self):
        """Bytecode que desequilibra a pilha (aceito pelo verificador) vira erro interno, sem derrubar o processo."""
        from galo.compiler.bytecode import Op
        fonte = 'defina x como 1\nmostre x + 2\n'
        casos = {
            "desempilha_sem_valor": lambda co: [Op.POP, 0],
            "lista_sem_itens": lambda co: [Op.BUILD_LIST, 5],
            "retorno_sem_valor": lambda co: [Op.RETURN, 0],
            "chamada_sem_funcao": lambda co: [Op.CALL, 3],
            "registro_sem_valores": lambda co: [Op.STORE_INDEX, 0],
        }
        with tempfile.TemporaryDirectory() as pasta:
            for nome, prefixo in casos.items():
                modulo = compile_source(fonte, "t.galo").module
                co = modulo.code
                extra = prefixo(co)
                co.code = [int(x) for x in extra] + [x + 2 if (i % 2 == 1 and co.code[i - 1] in (
                    Op.JUMP, Op.JUMP_IF_FALSE, Op.JUMP_IF_FALSE_KEEP, Op.JUMP_IF_TRUE_KEEP, Op.FOR_ITER,
                    Op.FOR_ITER2, Op.SETUP_TRY)) else x for i, x in enumerate(co.code)]
                co.positions = [co.positions[0]] + list(co.positions)
                r = self._rodar_galoc(pasta, nome + ".galoc", modulo)
                self.assertIsNotNone(r, nome)
                self.assertGreaterEqual(r.returncode, 0, f"{nome}: processo derrubado por sinal")
                self.assertNotEqual(r.returncode, 0, nome)
                self.assertIn("pilha de operandos", r.stderr.decode("utf-8", "replace"), nome)
            # empilhar para sempre: CONST; JUMP para trás
            modulo = compile_source(fonte, "t.galo").module
            co = modulo.code
            co.code = [Op.CONST, 0, Op.JUMP, 0] + [x + 4 if (i % 2 == 1 and co.code[i - 1] == Op.JUMP) else x
                                                  for i, x in enumerate(co.code)]
            co.positions = [co.positions[0]] * 2 + list(co.positions)
            r = self._rodar_galoc(pasta, "sem_fim.galoc", modulo)
            self.assertIsNotNone(r)
            self.assertIn("pilha de operandos", r.stderr.decode("utf-8", "replace"))

    def test_instrucoes_trocadas_nao_derrubam(self):
        """Troca instruções por outras válidas para o verificador: o executável nunca cai por sinal."""
        from galo.compiler.bytecode import CodeObject, Op
        rnd = random.Random(11)
        fontes = []
        for nome in ("fatorial", "closures", "erros"):
            with open(os.path.join(EXEMPLOS, nome + ".galo"), encoding="utf-8") as f:
                fontes.append((nome, f.read()))
        derrubados = []
        with tempfile.TemporaryDirectory() as pasta:
            for i in range(120):
                nome, fonte = rnd.choice(fontes)
                modulo = compile_source(fonte, nome + ".galo").module
                codigos = [modulo.code]
                for c in modulo.code.consts:
                    if isinstance(c, CodeObject):
                        codigos.append(c)
                co = rnd.choice(codigos)
                n = len(co.code) // 2
                for _ in range(rnd.randint(1, 3)):
                    k = rnd.randrange(n - 1)
                    op = rnd.choice([Op.POP, Op.DUP, Op.CONST, Op.LOAD_LOCAL, Op.STORE_LOCAL, Op.ADD, Op.INDEX,
                                     Op.BUILD_LIST, Op.CALL, Op.JUMP, Op.JUMP_IF_FALSE, Op.FOR_ITER, Op.RETURN,
                                     Op.PRINT, Op.STORE_INDEX, Op.GET_FIELD, Op.SET_FIELD, Op.NOP])
                    if op in (Op.JUMP, Op.JUMP_IF_FALSE, Op.FOR_ITER):
                        arg = 2 * rnd.randrange(n)
                    elif op == Op.CONST:
                        arg = rnd.randrange(max(1, len(co.consts)))
                    elif op in (Op.LOAD_LOCAL, Op.STORE_LOCAL):
                        if co.nlocals == 0:
                            continue
                        arg = rnd.randrange(co.nlocals)
                    elif op in (Op.GET_FIELD, Op.SET_FIELD):
                        if not co.names:
                            continue
                        arg = rnd.randrange(len(co.names))
                    elif op in (Op.BUILD_LIST, Op.CALL, Op.PRINT):
                        arg = rnd.randrange(4)
                    else:
                        arg = 0
                    if op == Op.CONST and not co.consts:
                        continue
                    co.code[2 * k] = int(op)
                    co.code[2 * k + 1] = arg
                try:
                    load_module(dump_module(modulo))
                except GaloBytecodeError:
                    continue
                r = self._rodar_galoc(pasta, f"m{i}.galoc", modulo, timeout=5)
                if r is not None and (r.returncode < 0 or r.returncode == 101):
                    derrubados.append((i, r.returncode, r.stderr.decode("utf-8", "replace")[-300:]))
        self.assertEqual(derrubados, [])


SERVIDOR_DE_MEDICAO = """defina app como criar_servidor()
defina contagem como 0
app.get("/dados", função(pedido)
    contagem += 1
    retorne "GALO-HTTP-OK"
fim)
app.get("/total", função(pedido)
    retorne contagem
fim)
app.get("/parar", função(pedido)
    app.parar()
    retorne "tchau"
fim)
app.iniciar(inteiro(variável_ambiente("PORTA")))
mostre "encerrado com", contagem
"""


@unittest.skipUnless(DISPONIVEL, "o executável nativo (rust/target/release/galo) não foi compilado")
class TestServidorNativo(unittest.TestCase):
    """O servidor HTTP nativo atende conexões novas sem espera e encerra direito sob carga."""

    def setUp(self):
        import socket
        import time

        self._pasta = tempfile.TemporaryDirectory()
        programa = os.path.join(self._pasta.name, "servidor.galo")
        with open(programa, "w", encoding="utf-8") as f:
            f.write(SERVIDOR_DE_MEDICAO)
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.porta = s.getsockname()[1]
        self.proc = subprocess.Popen([GALO_RUST, "executar", programa], env=dict(os.environ, PORTA=str(self.porta)),
                                     stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
        limite = time.time() + 15
        while True:
            try:
                socket.create_connection(("127.0.0.1", self.porta), timeout=0.2).close()
                break
            except OSError:
                if self.proc.poll() is not None or time.time() > limite:
                    self.fail("o servidor nativo não abriu a porta")
                time.sleep(0.05)

    def tearDown(self):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=10)
        self.proc.stdout.close()
        self._pasta.cleanup()

    def _get(self, caminho, conexao=None):
        import http.client

        c = conexao or http.client.HTTPConnection("127.0.0.1", self.porta, timeout=10)
        c.request("GET", caminho, headers={} if conexao else {"Connection": "close"})
        r = c.getresponse()
        corpo = r.read()
        if conexao is None:
            c.close()
        return r.status, corpo

    def _parar(self):
        self.assertEqual(self._get("/parar"), (200, b"tchau"))
        return self.proc.wait(timeout=10), self.proc.stdout.read().strip()

    def test_conexoes_novas_atendidas_sem_espera(self):
        # A 0.3.0 consultava o ouvinte e dormia 5 ms com a fila vazia: cada conexão nova de um
        # cliente sequencial esperava ~5 ms (no Windows, ~15 ms). Sem a espera, fica bem abaixo de 1 ms.
        import statistics
        import time

        tempos = []
        for i in range(35):
            t0 = time.perf_counter()
            self.assertEqual(self._get("/dados"), (200, b"GALO-HTTP-OK"))
            if i >= 5:
                tempos.append((time.perf_counter() - t0) * 1000)
        self.assertLess(statistics.median(tempos), 3.0, f"latência por conexão nova (ms): {sorted(tempos)}")
        self.assertEqual(self._parar(), (0, "encerrado com 35"))

    def test_carga_concorrente_e_parada(self):
        import http.client
        import threading
        import time

        erros, feitos, trava = [], [0], threading.Lock()

        def cliente(i):
            manter = i % 2 == 0
            con = http.client.HTTPConnection("127.0.0.1", self.porta, timeout=20) if manter else None
            try:
                for _ in range(40):
                    status, corpo = self._get("/dados", con)
                    if (status, corpo) != (200, b"GALO-HTTP-OK"):
                        erros.append((i, status, corpo))
                    else:
                        with trava:
                            feitos[0] += 1
            except Exception as e:  # noqa: BLE001 — o teste só junta as falhas
                erros.append((i, repr(e)))
            finally:
                if con:
                    con.close()

        threads = [threading.Thread(target=cliente, args=(i,)) for i in range(16)]
        for t in threads:
            t.start()
        for t in threads:
            t.join(timeout=60)
        self.assertEqual(erros, [])
        self.assertEqual(feitos[0], 16 * 40)
        self.assertEqual(self._get("/total"), (200, str(16 * 40).encode()))
        # as threads de conexão ociosas não podem segurar o encerramento
        t0 = time.time()
        self.assertEqual(self._parar(), (0, f"encerrado com {16 * 40}"))
        self.assertLess(time.time() - t0, 5)


CICLOS = {
    # listas e mapas criados só com valores simples ficam fora do registro do coletor até
    # receberem um contêiner: cada caminho que põe um contêiner precisa registrá-los
    "adicionar": "defina a como []\n    adicionar(a, a)",
    "inserir": 'defina a como ["x"]\n    inserir(a, 1, a)',
    "indice": "defina a como [1, 2]\n    defina b como [a]\n    a[1] = b",
    "literal": 'defina a como [0]\n    defina b como [a, "t"]\n    a[1] = b',
    "mapa": 'defina m como {}\n    m["eu"] = [m]',
    "campo": 'defina m como {"a": 1}\n    m.a = [m]',
    "funcao": "defina guarda como []\n    defina f como função() retorne guarda fim\n    adicionar(guarda, f)",
}


@unittest.skipUnless(DISPONIVEL and hasattr(os, "wait4"), "precisa do executável nativo e de os.wait4")
class TestColetorNativo(unittest.TestCase):
    """Ciclos inalcançáveis são recolhidos: a memória não cresce com o número de ciclos criados."""

    def _pico(self, pasta, corpo, coletar=True):
        programa = os.path.join(pasta, "ciclos.galo")
        with open(programa, "w", encoding="utf-8") as f:
            f.write(f"para cada i em intervalo(1, 200000) faça\n    {corpo}\nfim\nmostre \"ok\"\n")
        env = dict(os.environ)
        if not coletar:
            env["GALO_COLETOR_LIMIAR"] = "1000000000"  # a coleta nunca chega a rodar
        # O pico de memória que o sistema informa para um processo inclui o que ele herdou de quem
        # o criou (o processo de testes, que depois de centenas de testes passa de 100 MiB e
        # esconderia a diferença). Um Python recém-iniciado, pequeno, cria a GALO e informa o pico.
        medidor = (
            "import os, subprocess, sys\n"
            "p = subprocess.Popen(sys.argv[1:], stdout=subprocess.PIPE)\n"
            "saida = p.stdout.read()\n"
            "p.stdout.close()\n"
            "_, status, uso = os.wait4(p.pid, 0)\n"
            "p.returncode = os.waitstatus_to_exitcode(status)\n"
            "print(os.waitstatus_to_exitcode(status), saida.strip().decode(), uso.ru_maxrss)\n"
        )
        r = subprocess.run([sys.executable, "-c", medidor, GALO_RUST, "executar", programa], env=env,
                           capture_output=True, text=True)
        codigo, saida, pico = r.stdout.split()
        self.assertEqual((codigo, saida), ("0", "ok"))
        return int(pico)  # KiB no Linux, bytes no macOS: só comparamos entre si

    def test_ciclos_sao_recolhidos(self):
        with tempfile.TemporaryDirectory() as pasta:
            base = self._pico(pasta, 'defina a como [1, "dois", 3.0]')
            for nome, corpo in CICLOS.items():
                with self.subTest(nome):
                    com = self._pico(pasta, corpo) - base
                    sem = self._pico(pasta, corpo, coletar=False) - base
                    # sem coleta, 200 mil ciclos ocupam dezenas de MiB; com coleta, quase nada
                    self.assertLess(com, sem * 0.5, f"crescimento com coleta {com}, sem coleta {sem}")


if __name__ == "__main__":
    unittest.main()
