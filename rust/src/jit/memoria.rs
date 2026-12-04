//! Memória executável para o código gerado pelo JIT.
//!
//! Cada função compilada ganha a sua própria região: escrita com permissão de leitura e escrita
//! e depois trocada para leitura e execução (nunca as duas ao mesmo tempo: W^X). No macOS com
//! Apple Silicon a região é pedida com MAP_JIT e a escrita é liberada só para esta thread
//! (pthread_jit_write_protect_np). Se o sistema recusar memória executável (alguns Linux
//! endurecidos), `com_codigo` devolve None e a GALO segue só com o interpretador.

pub struct Bloco {
    ptr: *mut u8,
    tam: usize,
}

impl Bloco {
    pub fn ptr(&self) -> *const u8 {
        self.ptr
    }

    /// Copia `codigo` para uma região executável nova.
    pub fn com_codigo(codigo: &[u8]) -> Option<Bloco> {
        if codigo.is_empty() {
            return None;
        }
        // múltiplo de 64 KiB: cobre páginas de 4 KiB e de 16 KiB
        let tam = (codigo.len() + 0xffff) & !0xffff;
        unsafe { sistema::alocar(codigo, tam).map(|ptr| Bloco { ptr, tam }) }
    }
}

impl Drop for Bloco {
    fn drop(&mut self) {
        unsafe { sistema::liberar(self.ptr, self.tam) }
    }
}

#[cfg(all(unix, not(all(target_os = "macos", target_arch = "aarch64"))))]
mod sistema {
    use std::ffi::c_void;

    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const PROT_EXEC: i32 = 4;
    const MAP_PRIVATE: i32 = 0x02;
    #[cfg(target_os = "macos")]
    const MAP_ANON: i32 = 0x1000;
    #[cfg(not(target_os = "macos"))]
    const MAP_ANON: i32 = 0x20;

    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
    }

    pub unsafe fn alocar(codigo: &[u8], tam: usize) -> Option<*mut u8> {
        let p = mmap(std::ptr::null_mut(), tam, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
        if p as isize == -1 || p.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(codigo.as_ptr(), p as *mut u8, codigo.len());
        if mprotect(p, tam, PROT_READ | PROT_EXEC) != 0 {
            munmap(p, tam);
            return None;
        }
        Some(p as *mut u8)
    }

    pub unsafe fn liberar(p: *mut u8, tam: usize) {
        munmap(p as *mut c_void, tam);
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod sistema {
    use std::ffi::c_void;

    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const PROT_EXEC: i32 = 4;
    const MAP_PRIVATE: i32 = 0x02;
    const MAP_ANON: i32 = 0x1000;
    const MAP_JIT: i32 = 0x800;

    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
        fn pthread_jit_write_protect_np(enabled: i32);
        fn sys_icache_invalidate(start: *mut c_void, len: usize);
    }

    pub unsafe fn alocar(codigo: &[u8], tam: usize) -> Option<*mut u8> {
        let p = mmap(std::ptr::null_mut(), tam, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANON | MAP_JIT, -1, 0);
        if p as isize == -1 || p.is_null() {
            return None;
        }
        pthread_jit_write_protect_np(0);
        std::ptr::copy_nonoverlapping(codigo.as_ptr(), p as *mut u8, codigo.len());
        pthread_jit_write_protect_np(1);
        sys_icache_invalidate(p, codigo.len());
        Some(p as *mut u8)
    }

    pub unsafe fn liberar(p: *mut u8, tam: usize) {
        munmap(p as *mut c_void, tam);
    }
}

#[cfg(windows)]
mod sistema {
    use std::ffi::c_void;

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 0x04;
    const PAGE_EXECUTE_READ: u32 = 0x20;

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, tipo: u32, protecao: u32) -> *mut c_void;
        fn VirtualProtect(addr: *mut c_void, size: usize, nova: u32, antiga: *mut u32) -> i32;
        fn VirtualFree(addr: *mut c_void, size: usize, tipo: u32) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn FlushInstructionCache(processo: *mut c_void, addr: *const c_void, size: usize) -> i32;
    }

    pub unsafe fn alocar(codigo: &[u8], tam: usize) -> Option<*mut u8> {
        let p = VirtualAlloc(std::ptr::null_mut(), tam, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if p.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(codigo.as_ptr(), p as *mut u8, codigo.len());
        let mut antiga = 0u32;
        if VirtualProtect(p, tam, PAGE_EXECUTE_READ, &mut antiga) == 0 {
            VirtualFree(p, 0, MEM_RELEASE);
            return None;
        }
        FlushInstructionCache(GetCurrentProcess(), p, codigo.len());
        Some(p as *mut u8)
    }

    pub unsafe fn liberar(p: *mut u8, _tam: usize) {
        VirtualFree(p as *mut c_void, 0, MEM_RELEASE);
    }
}

#[cfg(not(any(unix, windows)))]
mod sistema {
    pub unsafe fn alocar(_codigo: &[u8], _tam: usize) -> Option<*mut u8> {
        None
    }
    pub unsafe fn liberar(_p: *mut u8, _tam: usize) {}
}
