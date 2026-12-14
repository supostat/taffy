//! Laying a tree out again after one of its nodes changes allocates nothing once every buffer of the
//! layout algorithms has grown to the size it needs. The logger of `debug` and `profile` formats a
//! string for every node it enters, so the guarantee holds without those features.
#![cfg(all(
    feature = "std",
    feature = "taffy_tree",
    feature = "flexbox",
    feature = "grid",
    feature = "block_layout",
    not(feature = "debug"),
    not(feature = "profile")
))]

use std::alloc::{GlobalAlloc, Layout as AllocationLayout, System};
use std::cell::Cell;

use taffy::prelude::*;

/// Counts the allocations a thread makes while it is counting.
struct CountingAllocator;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn note_allocation() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
    }
}

// SAFETY: every call is passed on to the system allocator unchanged.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: AllocationLayout) -> *mut u8 {
        note_allocation();
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: AllocationLayout) {
        System.dealloc(pointer, layout)
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: AllocationLayout, new_size: usize) -> *mut u8 {
        note_allocation();
        System.realloc(pointer, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The allocations `work` makes on the current thread.
fn allocations_of(work: impl FnOnce()) -> usize {
    ALLOCATIONS.with(|count| count.set(0));
    COUNTING.with(|counting| counting.set(true));
    work();
    COUNTING.with(|counting| counting.set(false));
    ALLOCATIONS.with(Cell::get)
}

/// A column that holds a paragraph whose text grows, and beside it the containers whose layout
/// algorithms keep buffers: a row, a grid, a list and a positioned panel with an absolutely
/// positioned box below a box that is not positioned.
struct Page {
    tree: TaffyTree,
    root: NodeId,
    text: NodeId,
    table: NodeId,
    overlay: NodeId,
}

fn text_style(height: f32) -> Style {
    Style { size: Size { width: auto(), height: length(height) }, ..Default::default() }
}

fn cell() -> Style {
    Style { size: Size { width: auto(), height: length(20.0) }, ..Default::default() }
}

fn page() -> Page {
    let mut tree = TaffyTree::new();
    let text = tree.new_leaf(text_style(10.0)).unwrap();
    let paragraph = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[text]).unwrap();

    let square = || Style { size: Size { width: length(50.0), height: length(20.0) }, ..Default::default() };
    let first = tree.new_leaf(square()).unwrap();
    let second = tree.new_leaf(square()).unwrap();
    let row = tree.new_with_children(Style::default(), &[first, second]).unwrap();

    let cells: Vec<NodeId> = (0..4).map(|_| tree.new_leaf(cell()).unwrap()).collect();
    let table = tree
        .new_with_children(
            Style { display: Display::Grid, grid_template_columns: vec![length(50.0), fr(1.0)], ..Default::default() },
            &cells,
        )
        .unwrap();

    let item_text = tree.new_leaf(cell()).unwrap();
    let item = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[item_text]).unwrap();
    let list =
        tree.new_with_children(Style { flex_direction: FlexDirection::Column, ..Default::default() }, &[item]).unwrap();

    let overlay = tree
        .new_leaf(Style {
            position: Position::Absolute,
            inset: Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: auto() },
            size: Size { width: auto(), height: length(5.0) },
            ..Default::default()
        })
        .unwrap();
    let wrapper = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[overlay]).unwrap();
    let panel = tree
        .new_with_children(
            Style {
                display: Display::Block,
                position: Position::Relative,
                size: Size { width: auto(), height: length(30.0) },
                ..Default::default()
            },
            &[wrapper],
        )
        .unwrap();

    let root = tree
        .new_with_children(
            Style {
                flex_direction: FlexDirection::Column,
                size: Size { width: length(400.0), height: auto() },
                ..Default::default()
            },
            &[paragraph, row, table, list, panel],
        )
        .unwrap();
    Page { tree, root, text, table, overlay }
}

impl Page {
    fn lay_out(&mut self) {
        self.tree.compute_layout(self.root, Size::MAX_CONTENT).unwrap();
    }
}

#[test]
fn a_column_laid_out_again_as_its_text_grows_allocates_nothing() {
    let mut page = page();
    let grown_styles: Vec<Style> = [20.0, 30.0, 40.0, 50.0].into_iter().map(text_style).collect();
    let mut grown_styles = grown_styles.into_iter();
    page.lay_out();
    for _ in 0..3 {
        page.tree.set_style(page.text, grown_styles.next().unwrap()).unwrap();
        page.lay_out();
    }
    let last_style = grown_styles.next().unwrap();

    let grows = allocations_of(|| {
        page.tree.set_style(page.text, last_style).unwrap();
        page.lay_out();
    });
    let changes_in_place = allocations_of(|| {
        page.tree.mark_dirty(page.text).unwrap();
        page.lay_out();
    });

    assert_eq!(
        page.tree.layout(page.table).unwrap().location.y,
        70.0,
        "the table lies below the grown text and the row"
    );
    assert_eq!(page.tree.layout(page.overlay).unwrap().size.width, 400.0, "the overlay spans the panel");
    assert_eq!(grows, 0, "the layout after the text grew");
    assert_eq!(changes_in_place, 0, "the layout after the text changed in place");
}
