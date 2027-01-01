#[path="../programs/notepad/document.rs"]mod document;
use document::*;
#[test]fn full_document_navigation_undo_and_redo(){let mut d=Document::new();assert!(d.load(&vec![b'x';LIMIT]));assert!(!d.replace(0,0,b"a"));assert_eq!(d.length,LIMIT);assert!(d.replace(10,11,b"a"));assert!(d.replace(11,12,b"b"));assert!(d.replace(12,13,b"c"));d.undo();d.undo();d.undo();assert_eq!(&d.data[10..13],b"xxx");assert!(!d.dirty());d.redo();d.redo();d.redo();assert_eq!(&d.data[10..13],b"abc");assert!(d.dirty());assert!(d.mark_saved());assert!(!d.dirty());}
#[test]fn load_failures_preserve_data_and_normalization_is_bounded(){let mut d=Document::new();assert!(d.load(b"a\r\nb\tc"));assert_eq!(&d.data,b"a\nb    c");assert!(!d.load(&vec![9;LIMIT]));assert!(!d.load(b"bad\0"));assert_eq!(&d.data,b"a\nb    c");assert!(normalize(&vec![b'x';LIMIT]).is_some());assert!(normalize(&vec![b'x';LIMIT+1]).is_none());}
#[test]fn newline_heavy_index_and_resize_preserve_offsets(){let mut d=Document::new();assert!(d.load(&vec![10;LIMIT]));assert_eq!(d.line_count(),LIMIT+1);assert_eq!(d.position(LIMIT),(LIMIT,0));assert_eq!(d.offset(LIMIT,0),LIMIT);assert_eq!(d.screen_row_n::<96>(LIMIT),[32;96]);assert!(d.load(&vec![b'x';1000]));d.set_width(94);assert_eq!(d.position(100),(1,6));assert_eq!(d.offset(1,6),100);assert_eq!(d.selection_span(0,90,100),(90,94));d.set_width(78);assert_eq!(d.position(100),(1,22));}
#[test]fn editing_after_undo_discards_redo_and_history_is_bounded(){let mut d=Document::new();for b in b"abcdef"{let n=d.length;assert!(d.replace(n,n,&[*b]));}for _ in 0..8{d.undo();}assert_eq!(&d.data,b"ab");assert!(d.replace(2,2,b"z"));d.redo();assert_eq!(&d.data,b"abz");d.clear();assert_eq!(d.line_count(),1);assert!(!d.dirty());}

#[test]
fn find_wraps_in_both_directions_without_changing_the_document() {
    let mut doc = Document::new();
    assert!(doc.load(b"Alpha\nALPHA\nalpha"));
    assert_eq!(doc.find(b"alpha", 1, false), Some(6));
    assert_eq!(doc.find(b"ALPHA", doc.length, false), Some(0));
    assert_eq!(doc.find(b"alpha", 12, true), Some(6));
    assert_eq!(doc.find(b"ALPHA", 0, true), Some(12));
    assert_eq!(doc.find(b"", 0, false), None);
    assert_eq!(doc.find(b"missing", 0, false), None);
    assert!(!doc.dirty());
}

#[test]
fn replace_all_is_case_insensitive_non_overlapping_and_undoable_once() {
    let mut doc = Document::new();
    assert!(doc.load(b"AAA aa"));
    assert_eq!(doc.replace_all(b"aa", b"aaaa"), Some(2));
    assert_eq!(doc.data, b"aaaaA aaaa");
    doc.undo();
    assert_eq!(doc.data, b"AAA aa");
    assert!(!doc.dirty());
    doc.redo();
    assert_eq!(doc.data, b"aaaaA aaaa");
    assert_eq!(doc.replace_all(b"aa", b""), Some(4));
    assert_eq!(doc.data, b"A ");
}

#[test]
fn replace_all_over_size_limit_preserves_document_and_undo() {
    let mut doc = Document::new();
    assert!(doc.load(&vec![b'a'; LIMIT]));
    assert!(doc.replace(0, 1, b"B"));
    assert_eq!(doc.replace_all(b"a", b"aa"), None);
    assert_eq!(doc.data[0], b'B');
    assert_eq!(doc.length, LIMIT);
    doc.undo();
    assert!(!doc.dirty());
}
