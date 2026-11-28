//! Для тестов: счётчик выделений и освобождений памяти в своём потоке.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

/// Распределитель для тестов крейта: считает выделения и освобождения памяти в своём
/// потоке. Тесты идут параллельно, и чужие вызовы в счёт не попадают.
struct Counting;

fn count() {
    let _ = CALLS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: всё выделяет и освобождает System, здесь только счёт.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: те же условия, что у вызывающего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        // SAFETY: память выделена System с тем же layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Сколько раз этот поток выделял или освобождал память.
pub(crate) fn heap_calls() -> usize {
    CALLS.with(Cell::get)
}
