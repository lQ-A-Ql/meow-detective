//! Test fixture builders for integration tests.

mod erofs;
mod ext4;
mod f2fs;
mod registry;
mod windows;

pub use erofs::minimal_erofs_image;
pub use ext4::{
    linux_root_ext4_image, linux_root_ext4_image_os_release_files,
    linux_root_ext4_image_os_release_symlink, linux_root_ext4_image_usr_lib_os_release,
    linux_root_ext4_image_with_initramfs, linux_root_ext4_image_without_boot_assets,
    minimal_ext4_image,
};
pub use f2fs::{minimal_f2fs_image, FILE_INODE, ROOT_INODE};
pub use registry::{
    allocate_registry_cell, initialize_registry_cells, synthetic_software_hive,
    synthetic_system_hive, SOFTWARE_CURRENT_BUILD, SOFTWARE_DISPLAY_VERSION, SOFTWARE_HIVE_NAME,
    SOFTWARE_INSTALL_DATE, SOFTWARE_PRODUCT_ID, SOFTWARE_PRODUCT_NAME, SOFTWARE_REGISTERED_OWNER,
    SYSTEM_COMPUTER_NAME, SYSTEM_HIVE_NAME, SYSTEM_TIMEZONE,
};
pub use windows::{build_lnk, build_prefetch_v30, build_recycle_bin_i};
