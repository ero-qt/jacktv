mod https;
mod install;
mod install_packages;
mod install_script;
mod install_units;
mod isolation;
mod jackett_key;
mod logs;
mod memory;
mod polkit;
mod program;
mod shutdown;
mod tunnel;
mod units;

use std::sync::LazyLock;

use deployment::build_image;
use testcontainers::GenericImage;

static IMAGE: LazyLock<GenericImage> = LazyLock::new(|| build_image(crate::CONTAINERFILE));
