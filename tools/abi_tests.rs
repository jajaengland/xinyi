#![allow(dead_code)]
#[path="../src/monitor_protocol.rs"] mod monitor;
#[path="../src/permissions.rs"] mod permissions;
#[path="../src/deferred_io.rs"] mod deferred_io;
#[path="../src/directory_protocol.rs"] mod directory;
#[path="../src/window_protocol.rs"] mod window;
#[path="../src/pixel_protocol.rs"] mod pixel;
#[path="../src/hardware_model.rs"] mod hardware;
#[path="../src/wallpaper_model.rs"] mod wallpaper;
#[path="../src/stream_protocol.rs"] mod stream;
#[path="../src/syscall_frame.rs"] mod frame;
use permissions::Profile::{Trusted, Media, ReadOnly, Isolated};
use std::mem::{offset_of, size_of};

#[test]
fn legacy_wire_layouts() {
    macro_rules! layout {
        ($ty:ty, $size:expr, $($field:ident:$offset:expr),+) => {
            assert_eq!(size_of::<$ty>(), $size, stringify!($ty));
            $(assert_eq!(offset_of!($ty,$field), $offset, stringify!($field));)+
        }
    }
    layout!(window::Event,20,kind:0,code:4,x:8,y:12,buttons:16);
    layout!(window::Draw,32,kind:0,x:4,y:8,width:12,height:16,color:20,pointer:24,length:28);
    layout!(pixel::Blit,20,x:0,y:4,width:8,height:12,pixels:16);
    layout!(directory::Entry,24,name:0,length:12,size:16,flags:20);
    layout!(directory::Listing,776,entries:0,count:768,total:772);
    layout!(directory::Transfer,220,source:0,destination:105,source_length:210,destination_length:212,operation:214,volume:216);
    layout!(directory::FileClipboard,3468,paths:0,lengths:3360,flags:3424,count:3456,cut:3458,volume:3460,version:3464);
    layout!(stream::FileRequest,20,path:0,path_length:4,data:8,length:12,volume:16);
    layout!(stream::Request,24,path:0,path_length:4,data:8,length:12,volume:16,offset:20);
    layout!(monitor::Snapshot,1808,ticks:0,history:32,rows:1232);
    layout!(monitor::Row,48,sectors:0,name:16,pid:24,state:40);
    layout!(hardware::Snapshot,3092,count:0,audio:8,devices:20);
    layout!(wallpaper::Request,112,path:0,mode:105,length:106,volume:108);
    assert_eq!([window::KEY,window::POINTER,window::CLOSE,window::RESET,window::RESIZE,
                window::DRAG_OVER,window::DROP,window::DRAG_END,window::SCROLL,window::VOLUMES_CHANGED],
               [1,2,3,4,5,6,7,8,9,10]);
}

#[test]
fn published_numbers_and_access_match_kernel() {
    let mut numbers = Vec::new();
    for line in include_str!("../sdk/SYSCALLS.md").lines() {
        let columns: Vec<_> = line.split('|').map(str::trim).collect();
        let Some(n) = columns.get(1).and_then(|s| s.parse::<u32>().ok()) else { continue };
        assert_eq!(columns.len(),8);
        numbers.push(n);
        for profile in [Trusted, Media, ReadOnly, Isolated] {
            for op in (0..=9).chain([u32::MAX]) {
                let expected = match columns[6] {
                    "T" => false, "A" => true, "M" => profile==Media,
                    "R" => profile!=Isolated, "Q" => op==0,
                    "S" => op==0 && profile==Media,
                    "D" => profile!=Isolated && (2..=4).contains(&op),
                    gate => panic!("unknown gate {gate}"),
                };
                assert_eq!(profile.allows(n,op),profile==Trusted || expected,"{profile:?} call {n} op {op}");
            }
        }
    }
    assert_eq!(numbers,[1,4,20].into_iter().chain(50..=109).collect::<Vec<_>>());
    assert_eq!([Trusted.mask(),Media.mask(),ReadOnly.mask(),Isolated.mask()],[63,33,1,0]);
}

#[test]
fn worker_checks_routing_authority_and_epoch_before_dispatch() {
    for n in 0..=109 {
        for op in 0..=5 {
            let queued = matches!(n,57|58|78..=81|88..=94|102)
                || (n==84 && op==2) || (n>=106 && n<=108 && op!=0);
            assert_eq!(deferred_io::handles(n,op),queued);
            for p in [Trusted,Media,ReadOnly,Isolated] {
                let check = |epoch| deferred_io::validate(n,op,p,17,epoch);
                if !p.allows(n,op) {
                    assert_eq!(check(17),Err(-13));
                    assert_eq!(check(18),Err(-13));
                } else if queued {
                    assert_eq!(check(17),Ok(()));
                    assert_eq!(check(18),Err(-116));
                } else {
                    assert_eq!(check(17),Err(-38));
                }
            }
        }
    }
}
