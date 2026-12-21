#![cfg(windows)]
use platform_win32::takeover;
use std::path::PathBuf;

#[test]
#[ignore = "仅在隔离 VMware 客机中运行"]
fn lab_all_takeovers() {
    let base=std::env::current_exe().unwrap().parent().unwrap().to_owned();
    assert_eq!(base,PathBuf::from(std::env::var_os("LUMA_VM_TAKEOVER_DIR").unwrap()));
    assert!(base.file_name().unwrap().to_string_lossy().starts_with("LumaUI-"));
    assert!(std::path::Path::new(r"\\vmware-host\Shared Folders\Luma\run40.cmd").is_file());
    assert_eq!(takeover::read().unwrap(),[false;4]);
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            for key in [2,3,1,0] {let _=takeover::set(key,false);}
        }
    }
    let _guard=Reset;
    let mut old=0u8;
    for n in 1u8..=16 {
        let v=n%16;
        let g=v^(v>>1);
        let next=(g&3)|((g&8)>>1)|((g&4)<<1);
        let index=(next^old).trailing_zeros() as usize;
        let wanted=std::array::from_fn(|i|next&(1<<i)!=0);
        let actual=takeover::set(index,wanted[index]).unwrap();
        println!("verified {next:04b} = {actual:?}");
        assert_eq!(actual,wanted);
        if next==15 {
            println!("capabilities {:?}",takeover::descriptions());
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        old=next;
    }
}
