"""Monta os instaladores da GALO para Windows, macOS e Linux.

Uso, na raiz do repositório:

    python3 instalador/construir.py linux-x64 windows-x64     # no Linux (o .exe usa o makensis)
    python3 instalador/construir.py macos-arm64 macos-x64     # no macOS (usa o pkgbuild)

Cada instalador leva só o executável nativo `galo` (compilador, máquina virtual, REPL e
servidor de linguagem num único programa, feito em Rust a partir de rust/), a extensão para
VS Code, Cursor e VSCodium (galo.vsix), os ícones dos arquivos .galo e a licença. Não há
Python dentro: nada a instalar além do próprio `galo`.

O executável é compilado aqui mesmo com o cargo (`--target` de cada alvo). Para usar um já
compilado, passe --binario ALVO=CAMINHO (por exemplo, --binario linux-x64=rust/target/release/galo).

Resultado, em dist/instaladores/:
  GALO-Instalador-Windows.exe               instalador gráfico, por usuário (sem administrador)
  GALO-Instalador-macOS-AppleSilicon.pkg     Macs com chip M1, M2, M3...
  GALO-Instalador-macOS-Intel.pkg            Macs com processador Intel
  GALO-Instalador-Linux                     instalador gráfico para Linux, por usuário (sem root)
  galo-linux-amd64.deb                      Debian, Ubuntu, Mint...
  galo-linux-x64.tar.gz                     qualquer Linux, sem root (sh instalar.sh)
"""

from __future__ import annotations

import argparse
import glob
import io
import os
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile

AQUI = os.path.dirname(os.path.abspath(__file__))
RAIZ = os.path.dirname(AQUI)
RUST = os.path.join(RAIZ, "rust")

ALVOS = {
    # musl: um executável estático, que roda em qualquer distribuição Linux (mesmo as antigas)
    "linux-x64": {"triplo": os.environ.get("GALO_TRIPLO_LINUX", "x86_64-unknown-linux-musl"), "sistema": "linux",
                  "exe": "galo"},
    "windows-x64": {"triplo": os.environ.get("GALO_TRIPLO_WINDOWS", "x86_64-pc-windows-gnu"), "sistema": "windows",
                    "exe": "galo.exe"},
    "macos-arm64": {"triplo": "aarch64-apple-darwin", "sistema": "macos", "exe": "galo", "nome": "AppleSilicon",
                    "arquiteturas": "arm64"},
    "macos-x64": {"triplo": "x86_64-apple-darwin", "sistema": "macos", "exe": "galo", "nome": "Intel",
                  "arquiteturas": "x86_64,arm64"},
}


def versao_galo() -> str:
    with open(os.path.join(RAIZ, "galo", "__init__.py"), encoding="utf-8") as f:
        return re.search(r'__version__ = "([^"]+)"', f.read()).group(1)


def compilar_galo(alvo: str) -> str:
    """Compila o executável nativo para o alvo (cargo build --release --target ...)."""
    info = ALVOS[alvo]
    cargo = os.environ.get("CARGO") or shutil.which("cargo")
    if not cargo:
        sys.exit("cargo (Rust) não encontrado: instale o Rust (https://rustup.rs) ou indique o caminho em CARGO")
    print(f"  compilando o galo nativo ({info['triplo']})...")
    subprocess.run([cargo, "build", "--release", "--locked", "--target", info["triplo"],
                    "--manifest-path", os.path.join(RUST, "Cargo.toml")], check=True)
    return os.path.join(RUST, "target", info["triplo"], "release", info["exe"])


def gerar_vsix(destino: str) -> None:
    r = subprocess.run([sys.executable, os.path.join(RAIZ, "vscode-extension", "empacotar.py")],
                       capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit("não foi possível empacotar a extensão:\n" + r.stdout + r.stderr)
    gerados = sorted(glob.glob(os.path.join(RAIZ, "vscode-extension", "*.vsix")), key=os.path.getmtime)
    shutil.copy(gerados[-1], destino)


def montar(alvo: str, trabalho: str, binario: str | None) -> str:
    """Pasta com o executável galo, galo.vsix e a licença."""
    info = ALVOS[alvo]
    base = os.path.join(trabalho, alvo)
    shutil.rmtree(base, ignore_errors=True)
    os.makedirs(base)
    origem = binario or compilar_galo(alvo)
    destino = os.path.join(base, info["exe"])
    shutil.copy(origem, destino)
    os.chmod(destino, 0o755)
    gerar_vsix(os.path.join(base, "galo.vsix"))
    shutil.copy(os.path.join(RAIZ, "LICENSE"), os.path.join(base, "LICENSE"))
    return base


def tamanho_kb(pasta: str) -> int:
    total = 0
    for raiz, _, arquivos in os.walk(pasta):
        for a in arquivos:
            caminho = os.path.join(raiz, a)
            if not os.path.islink(caminho):
                total += os.path.getsize(caminho)
    return total // 1024 + 1


def escrever(caminho: str, texto: str, executavel: bool = False) -> None:
    os.makedirs(os.path.dirname(caminho), exist_ok=True)
    with open(caminho, "w", encoding="utf-8", newline="\n") as f:
        f.write(texto)
    os.chmod(caminho, 0o755 if executavel else 0o644)


def adicionar_ao_tar(tar: tarfile.TarFile, origem: str, nome: str) -> None:
    def normalizar(info: tarfile.TarInfo) -> tarfile.TarInfo:
        info.uid = info.gid = 0
        info.uname = info.gname = "root"
        return info
    tar.add(origem, nome, filter=normalizar)


# ------------------------------------------------------------------ Linux

def pacote_tar_linux(base: str, saida: str) -> str:
    pasta = "galo-linux-x64"
    destino = os.path.join(saida, f"{pasta}.tar.gz")
    with tarfile.open(destino, "w:gz") as tar:
        for nome in ("galo", "galo.vsix", "LICENSE"):
            adicionar_ao_tar(tar, os.path.join(base, nome), f"{pasta}/{nome}")
        adicionar_ao_tar(tar, os.path.join(AQUI, "linux", "instalar.sh"), f"{pasta}/instalar.sh")
        for nome in ("galo.xml", "galo.desktop"):
            adicionar_ao_tar(tar, os.path.join(AQUI, "linux", nome), f"{pasta}/linux/{nome}")
        adicionar_ao_tar(tar, os.path.join(AQUI, "icones", "galo.svg"), f"{pasta}/icones/galo.svg")
    return destino


# Marca do fim do instalador gráfico: [executável][arquivos .tar.gz][tamanho u64][MARCA]
# (lida por instalador/interface/src/instalacao.rs).
MARCA_INSTALADOR = b"GALOINS1"


def compilar_interface() -> str:
    """O instalador gráfico do Linux (instalador/interface, em Rust com egui)."""
    pronto = os.environ.get("GALO_INSTALADOR_INTERFACE")
    if pronto:
        return pronto
    cargo = os.environ.get("CARGO") or shutil.which("cargo")
    if not cargo:
        sys.exit("cargo (Rust) não encontrado: instale o Rust (https://rustup.rs) ou indique o caminho em CARGO")
    manifesto = os.path.join(AQUI, "interface", "Cargo.toml")
    glibc = os.environ.get("GALO_INTERFACE_GLIBC")
    if glibc:
        # com o cargo-zigbuild, o executável funciona com glibc a partir desta versão (2.28 = Debian 10,
        # Ubuntu 18.10, RHEL 8); compilado direto, exigiria a glibc da máquina que compilou
        print(f"  compilando o instalador gráfico do Linux (glibc {glibc})...")
        triplo = f"x86_64-unknown-linux-gnu.{glibc}"
        subprocess.run([cargo, "zigbuild", "--release", "--locked", "--target", triplo, "--manifest-path", manifesto], check=True)
        return os.path.join(AQUI, "interface", "target", "x86_64-unknown-linux-gnu", "release", "galo-instalador")
    print("  compilando o instalador gráfico do Linux...")
    subprocess.run([cargo, "build", "--release", "--locked", "--manifest-path", manifesto], check=True)
    return os.path.join(AQUI, "interface", "target", "release", "galo-instalador")


def instalador_grafico_linux(base: str, saida: str, versao: str) -> str:
    """GALO-Instalador-Linux: a janela de instalação com os arquivos da GALO anexados ao final."""
    interface = compilar_interface()
    pacote = io.BytesIO()
    with tarfile.open(fileobj=pacote, mode="w:gz") as tar:
        def acrescentar(nome: str, dados: bytes, modo: int = 0o644) -> None:
            info = tarfile.TarInfo(nome)
            info.size = len(dados)
            info.mode = modo
            tar.addfile(info, io.BytesIO(dados))

        def ler(caminho: str) -> bytes:
            with open(caminho, "rb") as f:
                return f.read()

        acrescentar("galo", ler(os.path.join(base, "galo")), 0o755)
        acrescentar("galo.vsix", ler(os.path.join(base, "galo.vsix")))
        acrescentar("LICENSE", ler(os.path.join(base, "LICENSE")))
        acrescentar("galo.svg", ler(os.path.join(AQUI, "icones", "galo.svg")))
        acrescentar("galo.xml", ler(os.path.join(AQUI, "linux", "galo.xml")))
        acrescentar("galo.desktop", ler(os.path.join(AQUI, "linux", "galo.desktop")))
        acrescentar("versao", versao.encode())
    dados = pacote.getvalue()
    destino = os.path.join(saida, "GALO-Instalador-Linux")
    with open(interface, "rb") as f:
        executavel = f.read()
    with open(destino, "wb") as f:
        f.write(executavel + dados + struct.pack("<Q", len(dados)) + MARCA_INSTALADOR)
    os.chmod(destino, 0o755)
    return destino


def pacote_deb(base: str, saida: str, versao: str) -> str:
    raiz = os.path.join(os.path.dirname(base), "deb")
    shutil.rmtree(raiz, ignore_errors=True)
    os.makedirs(os.path.join(raiz, "usr/bin"))
    shutil.copy(os.path.join(base, "galo"), os.path.join(raiz, "usr/bin/galo"))
    os.chmod(os.path.join(raiz, "usr/bin/galo"), 0o755)
    os.makedirs(os.path.join(raiz, "usr/share/galo"))
    shutil.copy(os.path.join(base, "galo.vsix"), os.path.join(raiz, "usr/share/galo/galo.vsix"))
    os.makedirs(os.path.join(raiz, "usr/share/mime/packages"))
    shutil.copy(os.path.join(AQUI, "linux/galo.xml"), os.path.join(raiz, "usr/share/mime/packages/galo.xml"))
    for pasta, nome in (("apps", "galo.svg"), ("mimetypes", "text-x-galo.svg"), ("mimetypes", "application-x-galo-bytecode.svg")):
        destino = os.path.join(raiz, "usr/share/icons/hicolor/scalable", pasta, nome)
        os.makedirs(os.path.dirname(destino), exist_ok=True)
        shutil.copy(os.path.join(AQUI, "icones/galo.svg"), destino)
    with open(os.path.join(AQUI, "linux/galo.desktop"), encoding="utf-8") as f:
        escrever(os.path.join(raiz, "usr/share/applications/galo.desktop"), f.read().replace("@GALO@", "/usr/bin/galo"))
    with open(os.path.join(RAIZ, "LICENSE"), encoding="utf-8") as f:
        licenca = f.read()
    escrever(os.path.join(raiz, "usr/share/doc/galo/copyright"),
             "GALO — linguagem de programação em português\nhttps://github.com/JoaoPauloCMark/GALO\n\n" + licenca)
    escrever(os.path.join(raiz, "DEBIAN/control"), f"""Package: galo
Version: {versao}
Section: devel
Priority: optional
Architecture: amd64
Installed-Size: {tamanho_kb(raiz)}
Maintainer: Projeto GALO <https://github.com/JoaoPauloCMark/GALO>
Homepage: https://joaopaulocmark.github.io/GALO/
Description: GALO, linguagem de programação em português
 Linguagem de programação completa com sintaxe em português brasileiro: o comando
 galo (executar, compilar, repl, verificar), o servidor de linguagem para editores
 e o reconhecimento dos arquivos .galo, num único executável nativo.
""")
    escrever(os.path.join(raiz, "DEBIAN/postinst"), f"""#!/bin/sh
set -e
if [ "$1" = "configure" ]; then
    rm -rf /opt/galo  # versões anteriores traziam um Python próprio aqui
    if command -v update-mime-database >/dev/null 2>&1; then update-mime-database /usr/share/mime || true; fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q -f /usr/share/icons/hicolor || true; fi
    if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q /usr/share/applications || true; fi
    # extensão para editores: instala para quem chamou o sudo, se for o caso
    if [ -n "${{SUDO_USER:-}}" ] && [ "$SUDO_USER" != "root" ] && command -v sudo >/dev/null 2>&1; then
        sudo -u "$SUDO_USER" -H /usr/bin/galo extensao >/dev/null 2>&1 || true
    fi
fi
exit 0
""", True)
    escrever(os.path.join(raiz, "DEBIAN/postrm"), """#!/bin/sh
set -e
if [ "$1" = "remove" ] || [ "$1" = "purge" ]; then
    if command -v update-mime-database >/dev/null 2>&1; then update-mime-database /usr/share/mime || true; fi
    if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q /usr/share/applications || true; fi
fi
exit 0
""", True)
    destino = os.path.join(saida, "galo-linux-amd64.deb")
    subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", raiz, destino], check=True,
                   stdout=subprocess.DEVNULL)
    return destino


# ------------------------------------------------------------------ Windows

def pacote_windows(base: str, saida: str, versao: str) -> str:
    makensis = os.environ.get("MAKENSIS") or shutil.which("makensis")
    if not makensis:
        sys.exit("makensis (NSIS) não encontrado: instale o pacote nsis ou indique o caminho em MAKENSIS")
    shutil.copy(os.path.join(AQUI, "windows", "caminho.ps1"), os.path.join(base, "caminho.ps1"))
    shutil.copy(os.path.join(AQUI, "icones", "galo.ico"), os.path.join(base, "galo.ico"))
    for imagem in ("boas-vindas.bmp", "cabecalho.bmp"):
        shutil.copy(os.path.join(AQUI, "windows", imagem), os.path.join(base, imagem))
    with open(os.path.join(RAIZ, "LICENSE"), encoding="utf-8") as f:
        licenca = f.read()
    with open(os.path.join(base, "LICENSE.txt"), "w", encoding="utf-8-sig", newline="\r\n") as f:
        f.write(licenca)
    os.remove(os.path.join(base, "LICENSE"))
    destino = os.path.join(os.path.abspath(saida), "GALO-Instalador-Windows.exe")
    subprocess.run([makensis, "-V2", "-INPUTCHARSET", "UTF8", f"-DVERSAO={versao}", f"-DORIGEM={os.path.abspath(base)}",
                    f"-DSAIDA={destino}", os.path.join(AQUI, "windows", "galo.nsi")], check=True)
    return destino


# ------------------------------------------------------------------ macOS

def pacote_macos(alvo: str, base: str, saida: str, versao: str) -> str:
    if sys.platform != "darwin":
        sys.exit("os instaladores do macOS só podem ser gerados no macOS (pkgbuild e productbuild)")
    info = ALVOS[alvo]
    trabalho = os.path.dirname(base)
    raiz = os.path.join(trabalho, f"pkg-{alvo}")
    shutil.rmtree(raiz, ignore_errors=True)
    os.makedirs(os.path.join(raiz, "usr/local/bin"))
    os.makedirs(os.path.join(raiz, "usr/local/share/galo"))
    shutil.copy(os.path.join(base, "galo"), os.path.join(raiz, "usr/local/bin/galo"))
    os.chmod(os.path.join(raiz, "usr/local/bin/galo"), 0o755)
    for nome in ("galo.vsix", "LICENSE"):
        shutil.copy(os.path.join(base, nome), os.path.join(raiz, "usr/local/share/galo", nome))
    scripts = os.path.join(trabalho, f"scripts-{alvo}")
    shutil.rmtree(scripts, ignore_errors=True)
    os.makedirs(scripts)
    shutil.copy(os.path.join(AQUI, "macos", "postinstall"), os.path.join(scripts, "postinstall"))
    os.chmod(os.path.join(scripts, "postinstall"), 0o755)
    identificador = "io.github.joaopaulocmark.galo"
    componente = os.path.join(trabalho, f"galo-{alvo}.pkg")
    subprocess.run(["pkgbuild", "--root", raiz, "--identifier", identificador, "--version", versao,
                    "--install-location", "/", "--scripts", scripts, "--ownership", "recommended", componente], check=True)
    recursos = os.path.join(trabalho, f"recursos-{alvo}")
    shutil.rmtree(recursos, ignore_errors=True)
    shutil.copytree(os.path.join(AQUI, "macos", "recursos"), recursos)
    shutil.copy(os.path.join(RAIZ, "LICENSE"), os.path.join(recursos, "LICENSE.txt"))
    distribuicao = os.path.join(trabalho, f"distribution-{alvo}.xml")
    escrever(distribuicao, f"""<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>GALO {versao}</title>
    <background file="fundo.png" mime-type="image/png" alignment="bottomleft" scaling="none"/>
    <background-darkAqua file="fundo.png" mime-type="image/png" alignment="bottomleft" scaling="none"/>
    <welcome file="bem-vindo.html" mime-type="text/html"/>
    <license file="LICENSE.txt"/>
    <conclusion file="conclusao.html" mime-type="text/html"/>
    <options customize="never" require-scripts="false" hostArchitectures="{info['arquiteturas']}"/>
    <domains enable_localSystem="true"/>
    <choices-outline>
        <line choice="galo"/>
    </choices-outline>
    <choice id="galo" title="GALO" visible="false">
        <pkg-ref id="{identificador}"/>
    </choice>
    <pkg-ref id="{identificador}" version="{versao}" onConclusion="none">{os.path.basename(componente)}</pkg-ref>
</installer-gui-script>
""")
    destino = os.path.join(saida, f"GALO-Instalador-macOS-{info['nome']}.pkg")
    subprocess.run(["productbuild", "--distribution", distribuicao, "--resources", recursos,
                    "--package-path", trabalho, destino], check=True)
    return destino


def main() -> None:
    parser = argparse.ArgumentParser(description="Monta os instaladores da GALO.")
    parser.add_argument("alvos", nargs="+", choices=sorted(ALVOS))
    parser.add_argument("--saida", default=os.path.join(RAIZ, "dist", "instaladores"))
    parser.add_argument("--binario", action="append", default=[], metavar="ALVO=CAMINHO",
                        help="usa um executável galo já compilado para o alvo, em vez de compilar")
    args = parser.parse_args()
    binarios = dict(b.split("=", 1) for b in args.binario)
    versao = versao_galo()
    os.makedirs(args.saida, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="galo-instalador-") as trabalho:
        for alvo in args.alvos:
            print(f"{alvo}:")
            base = montar(alvo, trabalho, binarios.get(alvo))
            sistema = ALVOS[alvo]["sistema"]
            if sistema == "linux":
                gerados = [instalador_grafico_linux(base, args.saida, versao), pacote_tar_linux(base, args.saida),
                           pacote_deb(base, args.saida, versao)]
            elif sistema == "windows":
                gerados = [pacote_windows(base, args.saida, versao)]
            else:
                gerados = [pacote_macos(alvo, base, args.saida, versao)]
            for g in gerados:
                print(f"  {os.path.relpath(g, RAIZ)}  ({os.path.getsize(g) / 2**20:.1f} MiB)")


if __name__ == "__main__":
    main()
