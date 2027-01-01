#![allow(dead_code)]
#[path="../src/display_layout.rs"]mod display_layout;
#[path="../src/mouse_packet.rs"]mod mouse_packet;
#[path="../src/desktop_ui.rs"]mod desktop_ui;
#[path="../src/app_catalog.rs"]mod app_catalog;
#[path="../src/key_codes.rs"]mod key_codes;
#[path="../src/desktop_shell.rs"]mod desktop_shell;
use desktop_shell::{Shell,Task,Action};
#[test] fn launcher_scroll_follows_keyboard_selection_and_search() {
 let mut s=Shell::new();
 for i in 0..40u8 {let mut name=*b"APP00   BIN";name[3]=b'0'+i/10;name[4]=b'0'+i%10;s.catalog.add(&name,false);}
 s.key((1<<17)|27);assert!(s.open);
 s.key(0x108);assert_eq!(s.app_row,8);assert_eq!(s.menu_selection,Some(16));
 assert_eq!(click(&mut s,40,188),Some(Action::Launch(16)));
 s.key((1<<17)|27);s.key(0x105);assert_eq!(s.app_row,12);assert_eq!(s.menu_selection,Some(39));
 s.key(0x101);assert_eq!(s.app_row,0);assert_eq!(s.menu_selection,Some(0));
 for b in b"APP39" {s.key(*b as u32);}assert_eq!(s.filtered().1,1);assert_eq!(s.app_row,0);
 assert_eq!(s.key(10).1,Some(Action::Launch(39)));
}
#[test]
fn launcher_wheel_moves_one_row_and_scrollbar_drag_reaches_both_ends() {
    let mut s = Shell::new();
    for i in 0..39u8 {
        let mut name = *b"APP00   BIN";
        name[3] = b'0' + i / 10;
        name[4] = b'0' + i % 10;
        s.catalog.add(&name, false);
    }
    assert!(!s.scroll_apps(1));
    s.key(u32::from(desktop_shell::SUPER_KEY));
    assert!(s.scroll_apps(1));
    assert_eq!(s.visible_apps(39), 2..18);
    assert_eq!(s.menu_selection, None);
    let (track, thumb) = s.scrollbar(39).unwrap();
    let x = track.x + 4;
    assert!(s.input(x, thumb.y + 4, 1, false).0);
    assert_eq!(s.visible_apps(39), 2..18);
    assert!(!s.scroll_apps(-1));
    assert!(s.input(x + 60, track.y + track.h + 20, 1, false).0);
    assert_eq!(s.visible_apps(39), 24..39);
    assert!(s.input(x + 60, track.y - 20, 0, false).1.is_none());
    assert_eq!(s.visible_apps(39), 0..16);
    assert!(!s.scroll_apps(-1));
}
fn click(s:&mut Shell,x:i32,y:i32)->Option<Action> {s.input(x,y,1,false);s.input(x,y,0,false).1}
#[test] fn menu_consumes_outside_click_and_opens_above_taskbar() {
 let mut s=Shell::new();s.catalog.add(b"COUNTER BIN",false);click(&mut s,40,576);assert!(s.open);assert_eq!(s.menu().y,80);
 let(consumed,action,_)=s.input(700,200,1,false);assert!(consumed);assert!(action.is_none());assert!(!s.open);
 assert!(s.input(700,200,0,false).0);click(&mut s,40,576);assert_eq!(click(&mut s,40,188),Some(Action::Launch(0)));
}
#[test] fn task_buttons_select_pid_and_release_capture_is_cancellable() {
 let mut s=Shell::new();s.tasks[2]=Some(Task{pid:7,name:*b"NOTEPAD ",length:7});
 let x=s.task(2).x+20;assert_eq!(click(&mut s,x,576),Some(Action::Focus(7)));
 s.input(x,576,1,false);assert!(s.input(700,200,0,false).1.is_none());
 s.input(x,576,1,false);s.input(x,576,1,true);assert!(s.input(x,576,0,false).1.is_none());
 assert_eq!(click(&mut s,768,576),Some(Action::Exit));
}
#[test] fn empty_and_full_catalogs_fit_below_taskbar() {
 let mut s=Shell::new();click(&mut s,40,576);assert!(click(&mut s,40,188).is_none());
 for _ in 0..16 {s.catalog.add(b"COUNTER BIN",false);}let r=s.menu();assert!(r.y+r.h+6<=600);
}
#[test]
fn workspace_controls_and_root_menu() {
    let mut s=Shell::new();
    s.tasks[..4].copy_from_slice(&[Some(task(1)),Some(task(2)),Some(task(3)),Some(task(4))]);
    s.task_desks[..4].copy_from_slice(&[0,1,0,2]);
    s.focused=Some(1);
    assert_eq!(s.next_task(false),Some(3));
    assert_eq!(s.key((3<<17)|0x102).1,Some(Action::Desk(3,false)));
    assert_eq!(s.key((7<<16)|0x103).1,Some(Action::Desk(1,true)));
    for i in 0..4 {
        let r=Shell::pager(i);
        assert!(r.x>=s.task(3).x+s.task(3).w && r.x+r.w<=Shell::sound().x);
        s.modifiers=1<<16;
        assert_eq!(click(&mut s,r.x+5,r.y+6),Some(Action::Desk(i,true)));
    }
    s.catalog.add(b"TERMINALBIN",false);
    s.input(700,300,2,false);s.input(700,300,0,false);
    s.key(0x101);
    assert_eq!(s.key(10).1,Some(Action::Launch(0)));
}
fn task(pid:u32)->Task {Task{pid,name:*b"APP     ",length:3}}
#[test] fn keyboard_cycle_wraps_both_ways_and_skips_removed_slots() {
 let mut s=Shell::new();assert_eq!(s.next_task(false),None);assert_eq!(s.next_task(true),None);
 s.tasks[..4].copy_from_slice(&[Some(task(1)),None,Some(task(3)),Some(task(4))]);
 assert_eq!(s.next_task(false),Some(1));assert_eq!(s.next_task(true),Some(4));
 s.focused=Some(4);assert_eq!(s.next_task(false),Some(1));assert_eq!(s.next_task(true),Some(3));
 s.focused=Some(1);assert_eq!(s.next_task(false),Some(3));assert_eq!(s.next_task(true),Some(4));
 s.tasks[..4].copy_from_slice(&[None,None,Some(task(3)),None]);s.focused=Some(3);
 assert_eq!(s.next_task(false),Some(3));assert_eq!(s.next_task(true),Some(3));
}
#[test] fn apps_keyboard_navigation_launches_and_escape_does_not_reach_apps() {
 let mut s=Shell::new();for name in [b"COUNTER BIN",b"FILES   BIN",b"NOTEPAD BIN"] {s.catalog.add(name,false);}
 assert_eq!(s.key(27|(1<<17)),(true,None));assert!(s.open);assert_eq!(s.menu_selection,Some(0));
 s.key(0x100);assert_eq!(s.menu_selection,Some(2));s.key(0x101);assert_eq!(s.menu_selection,Some(0));
 s.key(0x105);assert_eq!(s.menu_selection,Some(2));s.key(0x104);s.key(0x103);
 assert_eq!(s.key(10),(true,Some(Action::Launch(1))));assert!(!s.open);
 assert_eq!(s.key(b'x' as u32),(false,None));s.key(27|(1<<17));
 assert_eq!(s.key(27),(true,None));assert!(!s.open);
 s.key(27|(1<<17));s.input(100,100,0,false);assert_eq!(s.menu_selection,None);
}
#[test] fn empty_apps_menu_accepts_navigation_without_launching() {
 let mut s=Shell::new();s.key(27|(1<<17));s.key(0x100);s.key(0x101);s.key(0x105);
 assert_eq!(s.key(10),(true,None));assert!(!s.open);
}
#[test] fn search_is_bounded_case_insensitive_and_never_launches_stale_results() {
 let mut s=Shell::new();for name in [b"COUNTER BIN",b"FILES   BIN",b"NOTEPAD BIN"] {s.catalog.add(name,false);}
 s.key(27|(1<<17));for b in b"note" {s.key(*b as u32);}
 assert_eq!(s.filtered().1,1);assert_eq!(s.key(10),(true,Some(Action::Launch(2))));
 s.key(27|(1<<17));for _ in 0..40 {s.key(b'z' as u32);}assert_eq!(s.query_len,24);assert_eq!(s.filtered().1,0);
 assert_eq!(s.key(10),(true,None));s.key(27|(1<<17));s.key(b'z' as u32);s.key(8);assert_eq!(s.filtered().1,3);
 let card=s.card(0);s.input(card.x+10,card.y+10,1,false);s.key(b'n' as u32);
 assert!(s.input(card.x+10,card.y+10,0,false).1.is_none());
}
#[test] fn hidden_desktop_shortcuts_cannot_steal_window_clicks() {
 let mut s=Shell::new();s.catalog.add(b"FILES   BIN",false);
 assert_eq!(click(&mut s,60,60),Some(Action::OpenRoot));
 s.background=false;assert_eq!(click(&mut s,60,60),None);
 s.background=true;s.input(60,60,1,false);s.input(60,60,1,true);assert!(s.input(60,60,0,false).1.is_none());
}
#[test] fn volume_popup_is_captured_bounded_and_outside_clicks_do_not_pass_through() {
 let mut s=Shell::new();click(&mut s,598,576);assert!(s.sound_open);
 assert_eq!(click(&mut s,700,512),Some(Action::Volume(0)));
 assert_eq!(click(&mut s,700,512),Some(Action::Volume(60)));
 for _ in 0..20 {click(&mut s,650,512);}assert_eq!(s.volume,100);
 for _ in 0..20 {click(&mut s,598,512);}assert_eq!(s.volume,0);
 assert!(s.input(300,200,1,false).0);assert!(!s.sound_open);assert!(s.input(300,200,0,false).0);
}

#[test] fn desktop_items_are_occluded_and_captured() {
 let mut s=Shell::new();s.file_count=1;s.files[0].name[..5].copy_from_slice(b"A.TXT");s.files[0].length=5;
 assert_eq!(click(&mut s,180,60),Some(Action::OpenDesktop(0)));
 s.background=false;assert!(click(&mut s,180,60).is_none());
 s.background=true;s.input(180,60,1,false);assert!(s.input(700,500,0,false).1.is_none());
 assert_eq!(click(&mut s,60,370),None);
}

#[test]
fn super_opens_apps_and_app_cards_can_drop_only_on_the_desktop() {
    let mut shell=Shell::new();
    shell.catalog.add(b"FILES   BIN",false);
    let super_key=u32::from(desktop_shell::SUPER_KEY);
    assert_eq!(shell.key(super_key),(true,None));
    assert!(shell.open);
    let card=shell.card(0);
    shell.input(card.x+10,card.y+10,1,false);
    shell.input(500,50,1,false);
    assert_eq!(shell.app_drag,Some(0));
    assert_eq!(shell.input(500,50,0,false).1,Some(Action::CreateShortcut(0,Shell::nearest_slot(500,50))));
    assert!(!shell.open);

    shell.key(super_key);
    shell.input(card.x+10,card.y+10,1,false);
    shell.input(500,50,1,false);
    shell.background=false;
    assert_eq!(shell.input(500,50,0,false).1,None);
    assert_eq!(shell.app_drag,None);

    shell.background=true;
    shell.input(card.x+10,card.y+10,1,false);
    shell.input(500,50,1,false);
    assert_eq!(shell.key(27),(true,None));
    assert_eq!(shell.input(500,50,0,false).1,None);
    assert!(!shell.open);
}
#[test] fn desktop_grid_fits_work_area_without_shortcut_overlap() {
 for i in 0..20 {let r=Shell::desktop_file(i);assert!(r.x>=132&&r.x+r.w<=548&&r.y+r.h<=544);for j in 0..i {let q=Shell::desktop_file(j);assert!(r.x>=q.x+q.w||q.x>=r.x+r.w||r.y>=q.y+q.h||q.y>=r.y+r.h);}}
}

#[test] fn rearranging_swaps_and_survives_directory_refresh() {
 let mut s=Shell::new();let mut files=[desktop_shell::DesktopEntry::EMPTY;20];
 files[0].name[0]=b'A';files[0].length=1;files[1].name[0]=b'B';files[1].length=1;
 s.update_files(files,2);s.arrange(0,1);assert_eq!(&s.slots[..2],&[1,0]);
 s.arrange(0,19);assert_eq!(&s.slots[..2],&[19,0]);s.update_files(files,2);assert_eq!(&s.slots[..2],&[19,0]);
 files.swap(0,1);s.update_files(files,2);assert_eq!(&s.slots[..2],&[0,19]);
 files[1]=desktop_shell::DesktopEntry::EMPTY;s.update_files(files,1);files[1].name[0]=b'C';files[1].length=1;s.update_files(files,2);assert_eq!(&s.slots[..2],&[0,1]);
 assert_eq!(Shell::nearest_slot(-100,-100),0);assert_eq!(Shell::nearest_slot(799,599),19);
}

#[test] fn layout_roundtrip_rejects_corruption_without_changing_positions() {
 let mut s=Shell::new();let mut files=[desktop_shell::DesktopEntry::EMPTY;20];files[0].name[0]=b'A';files[0].length=1;files[1].name[0]=b'B';files[1].length=1;s.update_files(files,2);s.arrange(0,19);
 let mut data=[0;305];let n=s.encode_layout(&mut data);let mut fresh=Shell::new();fresh.update_files(files,2);assert!(fresh.apply_layout(&data[..n]));assert_eq!(&fresh.slots[..2],&[19,1]);
 let before=fresh.slots;data[34]=19;assert!(!fresh.apply_layout(&data[..n]));assert_eq!(fresh.slots,before);assert!(!fresh.apply_layout(&data[..4]));
}

#[test] fn desktop_context_menu_clamps_captures_and_dismisses() {
 let mut s=Shell::new();assert!(s.input(799,543,2,false).0);s.input(799,543,0,false);
 let r=s.context_rect().unwrap();assert!(r.x+r.w<=800&&r.y+r.h<=544);assert_eq!(click(&mut s,r.x+20,r.y+165),Some(Action::OpenDesktop(21)));assert!(s.context.is_none());
 s.input(700,300,2,false);s.input(700,300,0,false);assert_eq!(s.key(27),(true,None));assert!(s.context.is_none());
 s.background=false;s.input(700,300,2,false);assert!(s.context.is_none());s.input(700,300,0,false);
 s.background=true;s.input(700,300,2,false);s.input(700,300,0,false);assert!(s.input(500,100,1,false).0);assert!(s.context.is_none());assert!(s.input(500,100,0,false).1.is_none());
}

#[test] fn desktop_multi_selection_and_group_arrangement_remain_unique() {
 let mut s=Shell::new();let mut files=[desktop_shell::DesktopEntry::EMPTY;20];for i in 0..4 {files[i].name[0]=b'A'+i as u8;files[i].length=1;}s.update_files(files,4);
 s.modifiers=1<<17;assert!(click(&mut s,180,60).is_none());assert!(click(&mut s,180,164).is_none());assert_eq!(s.selection,3);
 s.modifiers=0;s.arrange_group(0,6);assert_eq!(&s.slots[..4],&[6,7,2,3]);
 s.arrange_group(0,19);assert_eq!(&s.slots[..2],&[18,19]);
 s.slots=[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19];s.arrange_group(0,2);assert_eq!(&s.slots[..4],&[2,3,0,1]);
 s.modifiers=1<<17;click(&mut s,180,268);assert_eq!(s.selection,2);
 s.modifiers=1<<16;click(&mut s,180,60);assert_eq!(s.selection,13);
 s.modifiers=0;click(&mut s,700,500);assert_eq!(s.selection,0);
}

#[test] fn desktop_keyboard_selection_is_focus_scoped_and_uses_grid() {
 let mut s=Shell::new();let mut files=[desktop_shell::DesktopEntry::EMPTY;20];for i in 0..4 {files[i].name[0]=b'A'+i as u8;files[i].length=1;}s.update_files(files,4);
 s.slots[..4].copy_from_slice(&[0,1,5,6]);assert!(s.key(0x104).0);assert_eq!(s.selection,1);s.key(0x103);assert_eq!(s.selection,4);s.key(0x101|(1<<16));assert_eq!(s.selection,12);assert_eq!(s.key(10),(true,None));s.key(0x104);assert_eq!(s.key(10),(true,Some(Action::OpenDesktop(0))));
 s.key(65|(1<<17));assert_eq!(s.selection,15);s.key(27);assert_eq!(s.selection,0);
 s.keyboard=false;assert_eq!(s.key(0x104),(false,None));assert_eq!(s.key(65|(1<<17)),(false,None));
}

#[test] fn desktop_clipboard_shortcuts_are_focus_scoped() {
 let mut s=Shell::new();for (key,op) in [(b'c',0),(b'x',1),(b'v',2)] {assert_eq!(s.key(key as u32|(1<<17)),(true,Some(Action::FileAction(op))));}
 s.keyboard=false;assert_eq!(s.key(b'c' as u32|(1<<17)),(false,None));
}

#[test] fn desktop_context_clipboard_rows_match_selection() {
 let mut s=Shell::new();s.file_count=1;s.files[0].name[0]=b'A';s.files[0].length=1;
 s.input(180,60,2,false);s.input(180,60,0,false);let r=s.context_rect().unwrap();assert_eq!(r.h,150);assert_eq!(click(&mut s,r.x+10,r.y+75),Some(Action::FileAction(0)));
 s.input(700,500,2,false);s.input(700,500,0,false);let r=s.context_rect().unwrap();assert_eq!(r.h,210);assert_eq!(click(&mut s,r.x+10,r.y+135),Some(Action::FileAction(2)));
}

#[test]fn desktop_recycle_is_a_confirmation_request_and_focus_scoped(){
 let mut s=Shell::new();assert_eq!(s.key(0x106),(true,Some(Action::FileAction(3))));s.keyboard=false;assert_eq!(s.key(0x106),(false,None));
 s.file_count=1;s.files[0].name[0]=b'A';s.files[0].length=1;s.input(180,60,2,false);s.input(180,60,0,false);let r=s.context_rect().unwrap();assert_eq!(click(&mut s,r.x+10,r.y+135),Some(Action::FileAction(3)));
}

#[test]fn power_actions_require_captured_confirmation_and_cancel_without_launching(){use desktop_shell::Hit;let mut s=Shell::new();s.key((1<<17)|27);let b=s.power_button(Hit::Shutdown);assert_eq!(click(&mut s,b.x+10,b.y+10),None);assert_eq!(s.power,Some(false));assert_eq!(s.key(10),(true,None));assert_eq!(s.power,None);let b=s.power_button(Hit::Restart);click(&mut s,b.x+10,b.y+10);assert_eq!(s.key(9),(true,None));assert_eq!(s.key(10),(true,Some(Action::Power(true))));s.power=Some(false);let b=s.power_button(Hit::PowerConfirm);s.input(b.x+10,b.y+10,1,false);assert_eq!(s.input(b.x-10,b.y,0,false).1,None);assert_eq!(s.power,Some(false));assert_eq!(click(&mut s,b.x+10,b.y+10),Some(Action::Power(false)));}

#[test]
fn full_panel_hit_targets_and_workspace_cycle() {
    let mut s = Shell::new();
    for i in 0..8 { s.tasks[i]=Some(task(10+i as u32)); }
    for i in 0..8 {
        let r = s.task(i);
        assert!(r.x>=Shell::terminal().x+Shell::terminal().w && r.x+r.w<=Shell::pager(0).x);
        assert!(r.y>=Shell::bar().y && r.y+r.h<=600);
        assert_eq!(click(&mut s,r.x+4,r.y+4),Some(Action::Focus(10+i as u32)));
    }
    s.focused=Some(17);
    assert_eq!(s.next_task(false),Some(10));
    s.focused=Some(10);
    assert_eq!(s.next_task(true),Some(17));
    s.task_desks[7]=2;
    assert_eq!(s.next_task(true),Some(16));
    s.desk=2;
    assert_eq!(s.next_task(false),Some(17));
}

#[test]
fn focus_toggle_is_opt_in_and_terminal_button_launches() {
    let mut s=Shell::new();
    assert!(!s.pointer_focus);
    for enabled in [true,false] {
        s.input(700,500,2,false);
        s.input(700,500,0,false);
        let r=s.context_rect().unwrap();
        assert_eq!(click(&mut s,r.x+8,r.y+195),None);
        assert_eq!(s.pointer_focus,enabled);
        assert!(s.context.is_none());
    }
    s.catalog.add(b"TERMINALBIN",false);
    let r=Shell::terminal();
    assert_eq!(click(&mut s,r.x+15,r.y+15),Some(Action::Launch(0)));
}

#[test]
fn monitor_is_a_regular_catalog_application() {
    let mut s=Shell::new();
    s.catalog.add(b"MONITOR BIN",false);
    s.key((1<<17)|27);
    for &b in b"Monitor" {s.key(b as u32);}
    assert_eq!(s.key(10),(true,Some(Action::Launch(0))));
}
