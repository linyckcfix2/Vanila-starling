//! Custom GPU drivers on Android (arm64-v8a): Turnip, PanVK, RADV for Xclipse and other
//! Vulkan drivers, loaded through libadrenotools. A driver arrives as an `.adpkg`/`.zip`
//! package with a `meta.json`, as a `.zip` holding the driver library, or as the bare `.so`
//! library itself (the form Mali drivers are usually shared in). Packages live in
//! `gpu-drivers/` of the app's own files, never shared storage (`dlopen` refuses libraries
//! another user could change). The game never executes them; `android.rs` hands the chosen
//! folder to adrenotools before the renderer starts, probes the driver's Vulkan entry points
//! for the GPU it reports, and only then lets the renderer use them.
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The package manifest, at the archive's root (or one folder down).
pub const META: &str = "meta.json";
/// The chosen driver: the `gpu-drivers/` folder's name, or missing for the system driver.
const CURRENT: &str = "current";
/// Starts with the chosen driver that ended before the first frame.
const STARTS: &str = "starts";
/// Why the chosen driver was set aside, shown once.
const NOTICE: &str = "notice";
/// Where a custom driver's file accesses are redirected to
/// (`ADRENOTOOLS_DRIVER_FILE_REDIRECT`).
pub const REDIRECT: &str = "redirect";
/// Starts that ended before the first frame, after which the driver is set aside and the
/// system driver plays instead (a native mod's build is set aside after two as well).
pub const TRIES: u32 = 2;

/// The driver loaded this process (`set_active`, Android only): its folder id and the
/// `vkGetInstanceProcAddr` its libvulkan handle gave, for the renderer's Vulkan instance.
static ACTIVE: std::sync::OnceLock<(String, usize)> = std::sync::OnceLock::new();

/// Remember the custom driver this process plays with. Called once, before the renderer
/// starts; later calls keep the first.
pub fn set_active(id: &str, get_instance_proc_addr: usize) {
    let _ = ACTIVE.set((id.to_owned(), get_instance_proc_addr));
}

/// The custom driver was passed over after it answered the probe but could not open a
/// Vulkan device (`retire_custom_for_retry`): the system driver plays instead.
static CUSTOM_RETIRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The custom driver this process plays with, if any: `(folder id, vkGetInstanceProcAddr)`.
pub fn active() -> Option<(&'static str, usize)> {
    if CUSTOM_RETIRED.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    ACTIVE.get().map(|(id, addr)| (id.as_str(), *addr))
}

/// What the GPU itself reported through the custom driver's Vulkan entry points (`probe`):
/// the proof the custom driver, not the system's, answers Vulkan in this process.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveDriverInfo {
    /// The driver folder's name (`Driver::id`).
    pub id: String,
    /// `VkPhysicalDeviceProperties::deviceName`.
    pub device_name: String,
    /// `VkPhysicalDeviceDriverProperties::driverName` (empty when the driver reports none).
    pub driver_name: String,
    /// `VkPhysicalDeviceDriverProperties::driverInfo`.
    pub driver_info: String,
    /// `VkPhysicalDeviceDriverProperties::driverID`; 0 when the driver reports none.
    pub driver_id: u32,
    /// `VkPhysicalDeviceProperties::vendorID`.
    pub vendor_id: u32,
    /// `VkPhysicalDeviceProperties::driverVersion` (the vendor's own encoding).
    pub driver_version: u32,
    /// `VkPhysicalDeviceProperties::apiVersion`.
    pub api_version: u32,
}

impl ActiveDriverInfo {
    /// The driver as the GPU names it: name and info, whichever it reports.
    pub fn driver_label(&self) -> String {
        match (self.driver_name.trim(), self.driver_info.trim()) {
            ("", "") => String::new(),
            (name, "") => name.to_owned(),
            ("", info) => info.to_owned(),
            (name, info) => format!("{name} {info}"),
        }
    }
}

/// The probed identity of the custom driver this process plays with (`set_active_info`).
static ACTIVE_INFO: std::sync::OnceLock<ActiveDriverInfo> = std::sync::OnceLock::new();

/// Remember what the GPU reported through the custom driver. Called once, with `set_active`.
pub fn set_active_info(info: ActiveDriverInfo) {
    let _ = ACTIVE_INFO.set(info);
}

/// What the GPU reported through the custom driver, when one plays.
pub fn active_info() -> Option<&'static ActiveDriverInfo> {
    if CUSTOM_RETIRED.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    ACTIVE_INFO.get()
}

/// The custom driver as an adapter description's tail (`, custom GPU driver ...`), or
/// empty on the system driver: logs and crash reports name the package beside the GPU's
/// own report, so they show the custom driver is the one that answered.
pub fn adapter_suffix() -> String {
    active_info().map_or_else(String::new, |driver| {
        format!(
            ", custom GPU driver {} ({} on {})",
            driver.id,
            driver.driver_label(),
            driver.device_name
        )
    })
}

/// Why the chosen driver is not the one playing: its folder id and the reason, for the
/// GPU Drivers page. Set once at start; the system driver plays instead.
static FALLBACK: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

/// Record why the chosen driver was passed over at this start.
pub fn set_fallback(id: &str, reason: String) {
    let _ = FALLBACK.set((id.to_owned(), reason));
}

/// The chosen driver this start passed over, and why: `(folder id, reason)`.
pub fn fallback() -> Option<(&'static str, &'static str)> {
    FALLBACK
        .get()
        .map(|(id, reason)| (id.as_str(), reason.as_str()))
}

/// Whether a failed device open should be retried once on the system Vulkan driver
/// before any other backend: only for the custom driver's own first Vulkan try, never
/// for the software-adapter try and never twice.
pub fn retry_system_vulkan(
    custom_active: bool,
    vulkan_chosen: bool,
    allow_cpu: bool,
    order_has_vulkan: bool,
    retried: bool,
) -> bool {
    custom_active && vulkan_chosen && !allow_cpu && order_has_vulkan && !retried
}

/// Pass the custom driver over after its Vulkan device open failed, so the renderer
/// retries the same try on the system Vulkan driver instead of sidestepping to another
/// backend: the renderer's Vulkan entry points go back to the system's libvulkan, the
/// failure is recorded for the GPU Drivers page, and the custom driver no longer reads
/// as the one playing. True when the caller should make that retry.
pub fn retire_custom_for_retry(
    api: crate::graphics::GraphicsApi,
    allow_cpu: bool,
    order: &[wgpu::Backends],
    reason: String,
) -> bool {
    let vulkan_chosen = api == crate::graphics::GraphicsApi::Vulkan;
    let order_has_vulkan = order.iter().any(|b| b.contains(wgpu::Backends::VULKAN));
    let retried = CUSTOM_RETIRED.load(std::sync::atomic::Ordering::SeqCst);
    if !retry_system_vulkan(
        active().is_some(),
        vulkan_chosen,
        allow_cpu,
        order_has_vulkan,
        retried,
    ) {
        return false;
    }
    wgpu::hal::vulkan::set_custom_get_instance_proc_addr(0);
    let Some((id, _)) = ACTIVE.get() else {
        return false;
    };
    if CUSTOM_RETIRED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    set_fallback(id, reason.clone());
    log::warn!(
        "Horizon renderer: custom GPU driver {id} could not open a Vulkan device \
         ({reason}); trying the system Vulkan driver"
    );
    true
}

/// The `VkDriverId`s a package of this `meta.json` vendor reports when it is really the
/// driver answering: Mesa's (RADV, ANV, llvmpipe, Turnip, PanVK), Qualcomm's proprietary
/// Adreno driver, ARM's proprietary Mali driver. `None` for a vendor the schema does not
/// name (a bare library's, say): nothing to check the GPU's answer against.
pub fn vendor_driver_ids(vendor: &str) -> Option<&'static [u32]> {
    match vendor.trim().to_ascii_lowercase().as_str() {
        // RADV, Intel's Mesa driver, llvmpipe, Turnip, V3DV, PanVK, Venus, Dozen.
        "mesa" => Some(&[3, 6, 13, 18, 19, 20, 22, 23]),
        "qualcomm" => Some(&[8]),
        "arm" => Some(&[9]),
        "samsung" => Some(&[21]),
        _ => None,
    }
}

/// Whether the GPU's reported `driverID` can be the chosen package's driver: a driver that
/// reports no ID (0, older than `VK_KHR_driver_properties`) cannot be told apart, and a
/// package whose vendor names no known IDs is taken at its word. A known vendor answered by
/// another vendor's driver is the hook silently falling back to the system driver.
pub fn driver_matches(vendor: &str, driver_id: u32) -> bool {
    driver_id == 0 || vendor_driver_ids(vendor).is_none_or(|ids| ids.contains(&driver_id))
}

/// A driver package's `meta.json` (the AdrenoTools/Skyline `meta.json` schema, version 1).
/// Written back for a driver that arrived without one (a bare library), so the list reads
/// every installed driver the same way.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
pub struct Metadata {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default, rename = "packageVersion")]
    pub package_version: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default, rename = "driverVersion")]
    pub driver_version: String,
    /// The lowest Android API the package supports (`minApi`).
    #[serde(default, rename = "minApi")]
    pub min_api: i32,
    /// The driver library to load (`libraryName`): a file name, loaded from the folder.
    #[serde(default, rename = "libraryName")]
    pub library_name: String,
}

/// An installed driver: its folder's name and manifest.
#[derive(Clone, Debug)]
pub struct Driver {
    pub id: String,
    pub meta: Metadata,
}

impl Driver {
    /// The folder holding the driver's libraries.
    pub fn dir(&self) -> PathBuf {
        dir().join(&self.id)
    }

    /// The library adrenotools loads.
    pub fn library(&self) -> PathBuf {
        self.dir().join(&self.meta.library_name)
    }

    /// What the list shows: the name and the driver version.
    pub fn label(&self) -> String {
        if self.meta.driver_version.is_empty() {
            self.meta.name.clone()
        } else {
            format!("{} ({})", self.meta.name, self.meta.driver_version)
        }
    }
}

/// Where drivers are installed: the app's own files, never shared storage.
pub fn dir() -> PathBuf {
    crate::logging::private_home().join("gpu-drivers")
}

/// The installed drivers, by name.
pub fn list() -> Vec<Driver> {
    list_in(&dir())
}

fn list_in(dest: &Path) -> Vec<Driver> {
    let mut drivers = Vec::new();
    let Ok(entries) = std::fs::read_dir(dest) else {
        return drivers;
    };
    for entry in entries.flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        let folder = dest.join(&id);
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(folder.join(META)) else {
            continue;
        };
        let Ok(meta): Result<Metadata, _> = serde_json::from_str(&text) else {
            continue;
        };
        if !validate_library_name(&meta.library_name) || !folder.join(&meta.library_name).is_file()
        {
            continue;
        }
        drivers.push(Driver { id, meta });
    }
    drivers.sort_by(|a, b| a.meta.name.cmp(&b.meta.name).then(a.id.cmp(&b.id)));
    drivers
}

/// The chosen driver's folder name, if any and installed.
pub fn selected() -> Option<String> {
    selected_in(&dir())
}

fn selected_in(dest: &Path) -> Option<String> {
    let id = std::fs::read_to_string(dest.join(CURRENT))
        .ok()?
        .trim()
        .to_owned();
    if id.is_empty() || !dest.join(&id).is_dir() {
        return None;
    }
    list_in(dest).into_iter().find(|d| d.id == id).map(|d| d.id)
}

/// Choose the driver with this folder name for the next start; empty chooses the system driver.
pub fn select(id: &str) {
    select_in(id, &dir());
}

fn select_in(id: &str, dest: &Path) {
    let _ = std::fs::create_dir_all(dest);
    let _ = std::fs::write(dest.join(CURRENT), id);
}

/// Delete the driver with this folder name; the system driver plays next if it was chosen.
pub fn remove(id: &str) {
    let safe = !id.is_empty() && !id.contains(['/', '\\']) && id != "." && id != "..";
    if safe {
        let _ = std::fs::remove_dir_all(dir().join(id));
    }
    if selected().is_none() {
        let _ = std::fs::remove_file(dir().join(CURRENT));
    }
}

/// Whether `name` is a loadable library file name: a plain `.so` file, no folders.
pub fn validate_library_name(name: &str) -> bool {
    !name.is_empty()
        && name.ends_with(".so")
        && !name.contains(['/', '\\'])
        && Path::new(name).file_name().and_then(|f| f.to_str()) == Some(name)
}

/// Whether these first bytes are an AArch64 ELF library.
pub fn is_elf_aarch64(head: &[u8]) -> bool {
    head.len() >= 20
        && head[0..4] == [0x7f, b'E', b'L', b'F']
        && head[4] == 2 // 64-bit
        && u16::from_le_bytes([head[18], head[19]]) == 183 // EM_AARCH64
}

/// Whether a whole library exports a Vulkan driver entry point: `HMI` (an Android HAL
/// driver's module), `vk_icdGetInstanceProcAddr` (a Vulkan ICD) or `vkGetInstanceProcAddr`.
/// A library without one is not a driver the loader could ever pick, whatever its name says.
pub fn has_driver_entry(bytes: &[u8]) -> bool {
    dynsym_names(bytes).is_some_and(|names| {
        names.iter().any(|name| {
            matches!(
                name.as_str(),
                "HMI" | "vk_icdGetInstanceProcAddr" | "vkGetInstanceProcAddr"
            )
        })
    })
}

/// The defined dynamic symbol names of a 64-bit little-endian ELF, read through its
/// `PT_DYNAMIC` segment (section headers may be stripped; the dynamic segment may not).
/// `None` when the bytes are not such an ELF or its tables run outside the file: the file
/// is the player's, so every offset is checked before it is followed.
fn dynsym_names(bytes: &[u8]) -> Option<Vec<String>> {
    fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
    }
    fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]))
    }
    fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
        let mut raw = [0u8; 8];
        raw.copy_from_slice(bytes.get(at..at + 8)?);
        Some(u64::from_le_bytes(raw))
    }
    if bytes.len() < 64 || bytes[0..4] != [0x7f, b'E', b'L', b'F'] || bytes[4] != 2 || bytes[5] != 1
    {
        return None;
    }
    let phoff = usize::try_from(u64_at(bytes, 32)?).ok()?;
    let phentsize = usize::from(u16_at(bytes, 54)?);
    let phnum = usize::from(u16_at(bytes, 56)?);
    if phentsize < 56 || phnum == 0xffff {
        return None;
    }
    // Load segments map a virtual address to a file offset; the dynamic segment names the
    // symbol and string tables by virtual address.
    let mut loads: Vec<(u64, u64, u64)> = Vec::new();
    let mut dynamic: Option<(usize, usize)> = None;
    for i in 0..phnum {
        let at = phoff.checked_add(i.checked_mul(phentsize)?)?;
        let kind = u32_at(bytes, at)?;
        let offset = u64_at(bytes, at + 8)?;
        let vaddr = u64_at(bytes, at + 16)?;
        let filesz = u64_at(bytes, at + 32)?;
        match kind {
            1 => loads.push((vaddr, offset, filesz)),
            2 => dynamic = Some((usize::try_from(offset).ok()?, usize::try_from(filesz).ok()?)),
            _ => {}
        }
    }
    let (dyn_at, dyn_len) = dynamic?;
    let to_offset = |vaddr: u64| -> Option<usize> {
        loads.iter().find_map(|&(base, offset, filesz)| {
            (vaddr >= base && vaddr < base.checked_add(filesz)?)
                .then(|| usize::try_from(offset + (vaddr - base)).ok())?
        })
    };
    let (mut symtab, mut strtab, mut strsz, mut hash, mut gnu_hash) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut syment = 24u64;
    for i in 0..dyn_len / 16 {
        let at = dyn_at.checked_add(i.checked_mul(16)?)?;
        let tag = u64_at(bytes, at)? as i64;
        let value = u64_at(bytes, at + 8)?;
        match tag {
            0 => break,
            4 => hash = value,
            5 => strtab = value,
            6 => symtab = value,
            10 => strsz = value,
            11 => syment = value,
            0x6fff_fef5 => gnu_hash = value,
            _ => {}
        }
    }
    if symtab == 0 || strtab == 0 || strsz == 0 || syment < 24 {
        return None;
    }
    let symtab = to_offset(symtab)?;
    let strtab = to_offset(strtab)?;
    let strsz = usize::try_from(strsz).ok()?;
    bytes.get(strtab..strtab.checked_add(strsz)?)?;
    // The symbol count: the SysV hash table's chain count, or the GNU hash table's highest
    // bucket walked to its chain's end.
    let count = if hash != 0 {
        usize::try_from(u32_at(bytes, to_offset(hash)? + 4)?).ok()?
    } else if gnu_hash != 0 {
        let at = to_offset(gnu_hash)?;
        let buckets = usize::try_from(u32_at(bytes, at)?).ok()?;
        let symoffset = usize::try_from(u32_at(bytes, at + 4)?).ok()?;
        let bloom = usize::try_from(u32_at(bytes, at + 8)?).ok()?;
        let buckets_at = at.checked_add(16 + bloom.checked_mul(8)?)?;
        let mut highest = 0usize;
        for i in 0..buckets {
            highest = highest.max(usize::try_from(u32_at(bytes, buckets_at + i * 4)?).ok()?);
        }
        if highest < symoffset {
            symoffset
        } else {
            let chain_at = buckets_at.checked_add(buckets.checked_mul(4)?)?;
            let mut index = highest;
            loop {
                let value = u32_at(bytes, chain_at.checked_add((index - symoffset) * 4)?)?;
                index += 1;
                if value & 1 == 1 {
                    break index;
                }
                if index - highest > 1_000_000 {
                    return None;
                }
            }
        }
    } else {
        return None;
    };
    if count > 1_000_000 {
        return None;
    }
    let syment = usize::try_from(syment).ok()?;
    let mut names = Vec::new();
    for i in 0..count {
        let at = symtab.checked_add(i.checked_mul(syment)?)?;
        let name_at = usize::try_from(u32_at(bytes, at)?).ok()?;
        // Undefined symbols are imports, not exports: `st_shndx` 0.
        if name_at == 0 || u16_at(bytes, at + 6)? == 0 {
            continue;
        }
        let start = strtab.checked_add(name_at)?;
        let end = strtab.checked_add(strsz)?;
        let raw = bytes.get(start..end)?;
        let len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        names.push(String::from_utf8_lossy(&raw[..len]).into_owned());
    }
    Some(names)
}

/// Whether the device runs this driver: its `minApi` or older. (`meta.json` carries no
/// machine-readable GPU id, only display names, so generation matching is left to the
/// package author and the player; a driver for another GPU fails back to the system one.)
pub fn compatible(meta: &Metadata, device_api: i32) -> bool {
    device_api >= meta.min_api
}

/// The start may use the chosen driver: counts this start, and sets the driver aside with a
/// notice once `TRIES` starts in a row ended before the first frame. True for the system driver.
pub fn note_start() -> bool {
    note_start_in(&dir())
}

fn note_start_in(dest: &Path) -> bool {
    let Some(id) = selected_in(dest) else {
        return true;
    };
    let _ = std::fs::create_dir_all(dest);
    let count = std::fs::read_to_string(dest.join(STARTS))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if count >= TRIES
        && let Some(driver) = list_in(dest).into_iter().find(|d| d.id == id)
    {
        let _ = std::fs::remove_file(dest.join(CURRENT));
        let _ = std::fs::remove_file(dest.join(STARTS));
        let _ = std::fs::write(
            dest.join(NOTICE),
            format!(
                "The {} driver closed {} times before it showed, so Starling started with the system driver.",
                driver.label(),
                TRIES,
            ),
        );
        return false;
    }
    let _ = std::fs::write(dest.join(STARTS), (count + 1).to_string());
    true
}

/// The game showed its first frame: the chosen driver started.
pub fn note_first_frame() {
    note_first_frame_in(&dir());
}

fn note_first_frame_in(dest: &Path) {
    let _ = std::fs::remove_file(dest.join(STARTS));
}

/// Why the chosen driver was set aside, once.
pub fn take_notice() -> Option<String> {
    take_notice_in(&dir())
}

fn take_notice_in(dest: &Path) -> Option<String> {
    let path = dest.join(NOTICE);
    let notice = std::fs::read_to_string(&path)
        .ok()
        .filter(|n| !n.trim().is_empty())?;
    let _ = std::fs::remove_file(path);
    Some(notice)
}

/// Install the driver at `path`: a package whose `meta.json` (at the root or one folder
/// down) names the driver library, a `.zip` holding the library without a manifest, or the
/// bare `.so` library itself. Files land in a new `gpu-drivers/` folder named after `title`.
pub fn install_from_file(path: &Path, title: &str) -> Result<Driver, String> {
    // The hook libraries ship in the arm64-v8a APK only: anywhere else a driver could
    // never load, so say so instead of installing files the game would ignore.
    if !(cfg!(target_os = "android") && cfg!(target_arch = "aarch64")) {
        return Err("custom GPU drivers need Starling on an ARM64 phone".to_owned());
    }
    install_file_into(path, title, &dir())
}

fn install_file_into(path: &Path, title: &str, dest: &Path) -> Result<Driver, String> {
    let mut magic = [0u8; 4];
    let zipped = File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && magic == [b'P', b'K', 3, 4];
    if !zipped {
        return install_raw_into(path, title, dest);
    }
    let names = zip_names(path);
    match names.as_deref().and_then(manifest_prefix) {
        Some(prefix) if read_manifest(path, &prefix).is_some() => install_into(path, title, dest),
        _ => install_bare_zip_into(path, title, dest),
    }
}

/// The entry names of the archive at `path`, when it is one.
fn zip_names(path: &Path) -> Option<Vec<String>> {
    let archive = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    Some(
        archive
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .collect(),
    )
}

/// The library a manifest-less archive holds its driver in: a `vulkan.*.so` or
/// `libvulkan*.so` entry, or the archive's only `.so`. `None` when the archive holds no
/// library, or several with no driver name among them (its author ships a `meta.json`).
pub fn bare_library_candidate(names: &[String]) -> Option<String> {
    let libraries: Vec<&String> = names
        .iter()
        .filter(|n| n.rsplit('/').next().is_some_and(|b| b.ends_with(".so")))
        .collect();
    let named = libraries.iter().find(|n| {
        let base = n.rsplit('/').next().unwrap_or(n);
        base.starts_with("vulkan.") || base.starts_with("libvulkan")
    });
    match named {
        Some(name) => Some((*name).clone()),
        None => match libraries.as_slice() {
            [only] => Some((*only).clone()),
            _ => None,
        },
    }
}

/// The vendor a bare library's name gives away, for the proof check (`driver_matches`).
/// Only Mesa's driver names are unambiguous: `vulkan.mali.so` and `vulkan.adreno.so` are
/// HAL names ARM's, Qualcomm's and Mesa's drivers all ship under, so they say nothing and
/// the GPU's reported identity is taken at face value instead of guessed at.
fn infer_vendor(library_name: &str) -> &'static str {
    let name = library_name.to_ascii_lowercase();
    if [
        "freedreno",
        "turnip",
        "panvk",
        "panfrost",
        "radv",
        "xclipse",
    ]
    .iter()
    .any(|mark| name.contains(mark))
    {
        "Mesa"
    } else {
        ""
    }
}

/// The manifest a driver without one is installed under: its title, the vendor its library
/// name gives away, and the library itself. Written into the folder, so `list` reads it
/// like any package's.
fn synthesized_meta(title: &str, library_name: &str) -> Metadata {
    Metadata {
        name: title.to_owned(),
        vendor: infer_vendor(library_name).to_owned(),
        library_name: library_name.to_owned(),
        ..Metadata::default()
    }
}

fn write_meta(to: &Path, meta: &Metadata) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(meta).map_err(|e| format!("could not add the driver: {e}"))?;
    std::fs::write(to.join(META), text).map_err(|e| format!("could not add the driver: {e}"))
}

/// The library on disk is a driver this phone could load: an AArch64 ELF exporting a
/// Vulkan driver entry point.
fn check_library(bytes: &[u8], shown: &str) -> Result<(), String> {
    if bytes.len() < 20 || !is_elf_aarch64(&bytes[..20]) {
        return Err(format!("{shown} is not an ARM64 driver library"));
    }
    if !has_driver_entry(bytes) {
        return Err(format!(
            "{shown} exports no Vulkan driver entry (HMI or vk_icdGetInstanceProcAddr)"
        ));
    }
    Ok(())
}

/// Install a bare `.so`: the library itself, under a synthesized manifest.
fn install_raw_into(path: &Path, title: &str, dest: &Path) -> Result<Driver, String> {
    let shown = path.display();
    let size = std::fs::metadata(path)
        .map_err(|e| format!("could not read {shown}: {e}"))?
        .len();
    if size > MAX_EXTRACT_BYTES {
        return Err(format!("{shown} is too large to be a driver"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("could not read {shown}: {e}"))?;
    check_library(&bytes, &format!("{shown}"))?;
    let library_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| validate_library_name(n))
        .unwrap_or_else(|| "vulkan.custom.so".to_owned());
    let id = unique_title_in(title, dest);
    let to = dest.join(&id);
    let made = (|| -> Result<Metadata, String> {
        std::fs::create_dir_all(&to).map_err(|e| format!("could not add the driver: {e}"))?;
        std::fs::write(to.join(&library_name), &bytes)
            .map_err(|e| format!("could not add the driver: {e}"))?;
        let meta = synthesized_meta(title, &library_name);
        write_meta(&to, &meta)?;
        std::fs::create_dir_all(to.join(REDIRECT))
            .map_err(|e| format!("could not add the driver: {e}"))?;
        Ok(meta)
    })();
    match made {
        Ok(meta) => Ok(Driver { id, meta }),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&to);
            Err(error)
        }
    }
}

/// Install a `.zip` with no usable `meta.json`: its driver library (`bare_library_candidate`)
/// and the libraries beside it, under a synthesized manifest.
fn install_bare_zip_into(path: &Path, title: &str, dest: &Path) -> Result<Driver, String> {
    let shown = path.display();
    let names = zip_names(path).ok_or_else(|| format!("{shown} is not a driver package"))?;
    let candidate = bare_library_candidate(&names).ok_or_else(|| {
        format!("{shown} holds no driver (no {META} and no single driver library)")
    })?;
    let library_name = candidate
        .rsplit('/')
        .next()
        .filter(|n| validate_library_name(n))
        .ok_or_else(|| format!("{shown} holds no driver library"))?
        .to_owned();
    let mut archive =
        zip::ZipArchive::new(File::open(path).map_err(|e| format!("could not read {shown}: {e}"))?)
            .map_err(|_| format!("{shown} is not a driver package"))?;
    let id = unique_title_in(title, dest);
    let to = dest.join(&id);
    std::fs::create_dir_all(&to).map_err(|e| format!("could not add the driver: {e}"))?;
    let made = (|| -> Result<Metadata, String> {
        let installed = extract_package(&mut archive, "", &to, path)?;
        if installed == 0 || !to.join(&library_name).is_file() {
            return Err(format!("{shown} holds no driver files"));
        }
        let bytes = std::fs::read(to.join(&library_name))
            .map_err(|e| format!("could not add the driver: {e}"))?;
        check_library(&bytes, &format!("{shown}'s {library_name}"))?;
        let meta = synthesized_meta(title, &library_name);
        write_meta(&to, &meta)?;
        std::fs::create_dir_all(to.join(REDIRECT))
            .map_err(|e| format!("could not add the driver: {e}"))?;
        Ok(meta)
    })();
    match made {
        Ok(meta) => Ok(Driver { id, meta }),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&to);
            Err(error)
        }
    }
}

/// Extract a package's files flat by file name into `to`: the hook loads
/// `folder/libraryName`, so folders in the archive are not kept. A second file under the
/// same name (another folder's library over the validated one) is rejected, as is a
/// package unpacking past the size cap. Returns how many files landed.
fn extract_package(
    archive: &mut zip::ZipArchive<File>,
    prefix: &str,
    to: &Path,
    path: &Path,
) -> Result<usize, String> {
    let shown = path.display();
    let mut installed = 0;
    let mut seen = std::collections::HashSet::new();
    let mut remaining = MAX_EXTRACT_BYTES;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("{shown} cannot be read: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let Ok(rel) = name.strip_prefix(prefix.trim_end_matches('/')) else {
            continue;
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let Some(base) = rel.file_name().map(|b| b.to_string_lossy().into_owned()) else {
            continue;
        };
        if base.is_empty() || base != base.trim() || base.contains(['/', '\\']) {
            continue;
        }
        if !seen.insert(base.clone()) {
            return Err(format!("{shown} holds {base} twice"));
        }
        if entry.size() > remaining {
            return Err(format!("{shown} is too large to be a driver"));
        }
        let mut out =
            File::create(to.join(&base)).map_err(|e| format!("could not add the driver: {e}"))?;
        let written =
            io::copy(&mut entry, &mut out).map_err(|e| format!("could not add the driver: {e}"))?;
        remaining = remaining
            .checked_sub(written)
            .ok_or_else(|| format!("{shown} is too large to be a driver"))?;
        installed += 1;
    }
    Ok(installed)
}

/// The most a package may unpack: drivers are tens of megabytes; this stops archive bombs.
const MAX_EXTRACT_BYTES: u64 = 256 << 20;

fn install_into(path: &Path, title: &str, dest: &Path) -> Result<Driver, String> {
    let mut archive = zip::ZipArchive::new(
        File::open(path).map_err(|e| format!("could not read {}: {e}", path.display()))?,
    )
    .map_err(|_| format!("{} is not a driver package", path.display()))?;
    let names: Vec<String> = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok()?.enclosed_name())
        .filter_map(|p| p.to_str().map(str::to_owned))
        .collect();
    let prefix = names
        .iter()
        .any(|n| n == META)
        .then(String::new)
        .or_else(|| {
            names.iter().find_map(|n| {
                let (top, rest) = n.split_once('/')?;
                (rest == META).then(|| format!("{top}/"))
            })
        })
        .ok_or_else(|| format!("{} holds no driver (no {})", path.display(), META))?;
    let manifest: Metadata = {
        let mut entry = archive
            .by_name(&format!("{prefix}{META}"))
            .map_err(|_| format!("{} holds no driver (no {})", path.display(), META))?;
        let mut text = String::new();
        entry
            .read_to_string(&mut text)
            .map_err(|e| format!("{}'s {META} cannot be read: {e}", path.display()))?;
        serde_json::from_str(&text)
            .map_err(|e| format!("{}'s {META} is not a driver manifest: {e}", path.display()))?
    };
    if manifest.name.trim().is_empty() {
        return Err(format!("{}'s {META} names no driver", path.display()));
    }
    if !validate_library_name(&manifest.library_name) {
        return Err(format!(
            "{}'s {META} names no driver library ({})",
            path.display(),
            manifest.library_name
        ));
    }
    let library = format!("{prefix}{}", manifest.library_name);
    if !names.iter().any(|n| n == &library) {
        return Err(format!(
            "{} holds no {}",
            path.display(),
            manifest.library_name
        ));
    }
    {
        let mut entry = archive
            .by_name(&library)
            .map_err(|_| format!("{} holds no {}", path.display(), manifest.library_name))?;
        let mut head = [0u8; 20];
        entry.read_exact(&mut head).map_err(|_| {
            format!(
                "{}'s {} cannot be read",
                path.display(),
                manifest.library_name
            )
        })?;
        if !is_elf_aarch64(&head) {
            return Err(format!(
                "{}'s {} is not an ARM64 driver library",
                path.display(),
                manifest.library_name
            ));
        }
    }
    let id = unique_title_in(title, dest);
    let to = dest.join(&id);
    std::fs::create_dir_all(&to).map_err(|e| format!("could not add the driver: {e}"))?;
    let installed = extract_package(&mut archive, &prefix, &to, path).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&to);
    })?;
    if installed == 0 || !to.join(&manifest.library_name).is_file() {
        let _ = std::fs::remove_dir_all(&to);
        return Err(format!("{} holds no driver files", path.display()));
    }
    // The library on disk, as the hook will load it: what was validated above may have
    // been a different file under the same name.
    let library = std::fs::read(to.join(&manifest.library_name)).map_err(|e| {
        let _ = std::fs::remove_dir_all(&to);
        format!("could not add the driver: {e}")
    })?;
    if let Err(error) = check_library(
        &library,
        &format!("{}'s {}", path.display(), manifest.library_name),
    ) {
        let _ = std::fs::remove_dir_all(&to);
        return Err(error);
    }
    // The manifest the list reads.
    std::fs::create_dir_all(to.join(REDIRECT)).map_err(|e| {
        let _ = std::fs::remove_dir_all(&to);
        format!("could not add the driver: {e}")
    })?;
    Ok(Driver { id, meta: manifest })
}

/// `META` at the archive's root (""), or one folder down ("folder/").
pub fn manifest_prefix(names: &[String]) -> Option<String> {
    if names.iter().any(|n| n == META) {
        return Some(String::new());
    }
    names.iter().find_map(|n| {
        let (top, rest) = n.split_once('/')?;
        (rest == META).then(|| format!("{top}/"))
    })
}

/// The package's manifest, when it names a driver.
pub fn read_manifest(path: &Path, prefix: &str) -> Option<Metadata> {
    let mut archive = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut entry = archive.by_name(&format!("{prefix}{META}")).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    let meta: Metadata = serde_json::from_str(&text).ok()?;
    if meta.name.trim().is_empty() || !validate_library_name(&meta.library_name) {
        return None;
    }
    Some(meta)
}

/// A folder name made of `title` that `dest` has no folder of yet.
fn unique_title_in(title: &str, dest: &Path) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    let cleaned = if cleaned.is_empty() {
        "Driver".to_owned()
    } else {
        cleaned
    };
    if !dest.join(&cleaned).exists() {
        return cleaned;
    }
    (2..)
        .map(|n| format!("{cleaned} ({n})"))
        .find(|name| !dest.join(name).exists())
        .expect("an unused name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn elf_head(machine: u16, class: u8) -> Vec<u8> {
        let mut head = vec![0u8; 64];
        head[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        head[4] = class;
        head[18..20].copy_from_slice(&machine.to_le_bytes());
        head
    }

    /// A minimal AArch64 ELF library whose dynamic symbols are `symbols` (name, defined),
    /// after the null symbol: header, a load and a dynamic segment, the symbol and string
    /// tables, and a SysV or GNU hash table for the count.
    fn driver_elf(symbols: &[(&str, bool)], gnu_hash: bool) -> Vec<u8> {
        let count = symbols.len() + 1;
        let mut strtab = vec![0u8];
        let mut name_at = Vec::new();
        for (name, _) in symbols {
            name_at.push(strtab.len() as u32);
            strtab.extend_from_slice(name.as_bytes());
            strtab.push(0);
        }
        let phoff = 64usize;
        let dyn_at = phoff + 2 * 56;
        let hash_at = dyn_at + 6 * 16;
        let hash_len = if gnu_hash {
            16 + 8 + 4 + count.saturating_sub(1) * 4
        } else {
            8 + 4 + count * 4
        };
        let symtab_at = hash_at + hash_len;
        let strtab_at = symtab_at + count * 24;
        let total = strtab_at + strtab.len();
        let mut elf = vec![0u8; total];
        elf[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        elf[4] = 2; // 64-bit
        elf[5] = 1; // little-endian
        elf[18..20].copy_from_slice(&183u16.to_le_bytes());
        elf[32..40].copy_from_slice(&(phoff as u64).to_le_bytes());
        elf[54..56].copy_from_slice(&56u16.to_le_bytes());
        elf[56..58].copy_from_slice(&2u16.to_le_bytes());
        // PT_LOAD covering the file at virtual address 0, then PT_DYNAMIC.
        for (i, (kind, offset, filesz)) in [(1u32, 0u64, total as u64), (2, dyn_at as u64, 6 * 16)]
            .iter()
            .enumerate()
        {
            let at = phoff + i * 56;
            elf[at..at + 4].copy_from_slice(&kind.to_le_bytes());
            elf[at + 8..at + 16].copy_from_slice(&offset.to_le_bytes());
            elf[at + 16..at + 24].copy_from_slice(&offset.to_le_bytes());
            elf[at + 32..at + 40].copy_from_slice(&filesz.to_le_bytes());
        }
        let hash_tag: i64 = if gnu_hash { 0x6fff_fef5 } else { 4 };
        for (i, (tag, value)) in [
            (6i64, symtab_at as u64),
            (5, strtab_at as u64),
            (10, strtab.len() as u64),
            (hash_tag, hash_at as u64),
            (11, 24),
            (0, 0),
        ]
        .iter()
        .enumerate()
        {
            let at = dyn_at + i * 16;
            elf[at..at + 8].copy_from_slice(&tag.to_le_bytes());
            elf[at + 8..at + 16].copy_from_slice(&value.to_le_bytes());
        }
        if gnu_hash {
            elf[hash_at..hash_at + 4].copy_from_slice(&1u32.to_le_bytes()); // buckets
            elf[hash_at + 4..hash_at + 8].copy_from_slice(&1u32.to_le_bytes()); // symoffset
            elf[hash_at + 8..hash_at + 12].copy_from_slice(&1u32.to_le_bytes()); // bloom size
            let bucket_at = hash_at + 16 + 8;
            elf[bucket_at..bucket_at + 4].copy_from_slice(&1u32.to_le_bytes());
            for i in 1..count {
                let last = i + 1 == count;
                let at = bucket_at + 4 + (i - 1) * 4;
                elf[at..at + 4].copy_from_slice(&(last as u32).to_le_bytes());
            }
        } else {
            elf[hash_at..hash_at + 4].copy_from_slice(&1u32.to_le_bytes()); // buckets
            elf[hash_at + 4..hash_at + 8].copy_from_slice(&(count as u32).to_le_bytes());
        }
        for (i, ((_, defined), at)) in symbols.iter().zip(&name_at).enumerate() {
            let sym = symtab_at + (i + 1) * 24;
            elf[sym..sym + 4].copy_from_slice(&at.to_le_bytes());
            elf[sym + 6..sym + 8].copy_from_slice(&(*defined as u16).to_le_bytes());
        }
        elf[strtab_at..].copy_from_slice(&strtab);
        elf
    }

    #[test]
    fn only_plain_so_names_load() {
        assert!(validate_library_name("vulkan.ad07XX.so"));
        for bad in [
            "",
            "vulkan.so/",
            "../vulkan.so",
            "sub/vulkan.so",
            "vulkan\\x.so",
            "vulkan.dll",
            "vulkan.so ",
        ] {
            assert!(!validate_library_name(bad), "{bad}");
        }
    }

    #[test]
    fn only_64_bit_arm_libraries_load() {
        assert!(is_elf_aarch64(&elf_head(183, 2)));
        assert!(!is_elf_aarch64(&elf_head(62, 2))); // x86-64
        assert!(!is_elf_aarch64(&elf_head(40, 2))); // 32-bit ARM
        assert!(!is_elf_aarch64(&elf_head(183, 1))); // 32-bit ELF
        assert!(!is_elf_aarch64(&[0x7f, b'E', b'L']));
    }

    #[test]
    fn manifests_are_found_at_the_root_or_one_down() {
        assert_eq!(
            manifest_prefix(&["meta.json".into(), "vulkan.so".into()]),
            Some(String::new())
        );
        assert_eq!(
            manifest_prefix(&["Top/meta.json".into()]),
            Some("Top/".to_owned())
        );
        assert_eq!(manifest_prefix(&["readme.txt".into()]), None);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("horizon-gpu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn driver_zip(path: &Path, prefix: &str, library: &[u8]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let manifest = r#"{"name":"Turnip","driverVersion":"v25","minApi":28,"libraryName":"vulkan.ad07XX.so"}"#;
        z.start_file(format!("{prefix}{META}"), options).unwrap();
        z.write_all(manifest.as_bytes()).unwrap();
        z.start_file(format!("{prefix}vulkan.ad07XX.so"), options)
            .unwrap();
        z.write_all(library).unwrap();
        // Hostile and nested paths land flat, by file name, or not at all.
        z.start_file(format!("{prefix}sub/real.so"), options)
            .unwrap();
        z.write_all(b"nested").unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn packages_install_flat_by_title() {
        let dir = scratch("install");
        let package = dir.join("turnip.adpkg");
        driver_zip(&package, "", &driver_elf(&[("HMI", true)], false));
        let dest = dir.join("gpu-drivers");
        let first = install_into(&package, "Turnip", &dest).unwrap();
        assert_eq!(first.id, "Turnip");
        assert!(dest.join("Turnip/vulkan.ad07XX.so").is_file());
        assert!(dest.join("Turnip/real.so").is_file());
        assert!(dest.join("Turnip").join(REDIRECT).is_dir());
        // A hostile `..` entry never escapes the folder.
        assert!(!dest.join("evil.so").exists());
        let second = install_into(&package, "Turnip", &dest).unwrap();
        assert_eq!(second.id, "Turnip (2)");
        let missing = dir.join("empty.adpkg");
        driver_zip(&missing, "", b"short");
        assert!(install_into(&missing, "Short", &dest).is_err());
    }

    #[test]
    fn repeated_crashes_set_the_driver_aside() {
        let dir = scratch("starts");
        let package = dir.join("turnip.adpkg");
        driver_zip(&package, "", &driver_elf(&[("HMI", true)], false));
        install_into(&package, "Turnip", &dir).unwrap();
        select_in("Turnip", &dir);
        assert_eq!(selected_in(&dir).as_deref(), Some("Turnip"));
        assert!(note_start_in(&dir));
        assert!(note_start_in(&dir));
        assert!(!note_start_in(&dir));
        assert_eq!(selected_in(&dir), None);
        let notice = take_notice_in(&dir).expect("a notice");
        assert!(notice.contains("Turnip"), "{notice}");
        assert_eq!(take_notice_in(&dir), None);
        // The system driver always starts.
        assert!(note_start_in(&dir));
    }

    #[test]
    fn a_first_frame_clears_the_crash_count() {
        let dir = scratch("first-frame");
        let package = dir.join("turnip.adpkg");
        driver_zip(&package, "", &driver_elf(&[("HMI", true)], false));
        install_into(&package, "Turnip", &dir).unwrap();
        select_in("Turnip", &dir);
        assert!(note_start_in(&dir));
        note_first_frame_in(&dir);
        assert!(note_start_in(&dir));
        assert!(note_start_in(&dir));
        assert_eq!(selected_in(&dir).as_deref(), Some("Turnip"));
    }

    #[test]
    fn shadowed_libraries_are_rejected() {
        let dir = scratch("reject");
        // Same file name in another folder would overwrite the validated library: rejected.
        let evil = dir.join("evil.adpkg");
        let mut z = zip::ZipWriter::new(File::create(&evil).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let manifest = r#"{"name":"Evil","libraryName":"vulkan.evil.so"}"#;
        z.start_file(META, options).unwrap();
        z.write_all(manifest.as_bytes()).unwrap();
        z.start_file("vulkan.evil.so", options).unwrap();
        z.write_all(&elf_head(183, 2)).unwrap();
        z.start_file("nested/vulkan.evil.so", options).unwrap();
        z.write_all(&[0u8; 64]).unwrap();
        z.finish().unwrap();
        let error = install_into(&evil, "Evil", &dir).expect_err("shadowed library");
        assert!(error.contains("twice"), "{error}");
        assert!(!dir.join("Evil").exists());
    }

    #[test]
    fn only_libraries_exporting_a_driver_entry_load() {
        assert!(has_driver_entry(&driver_elf(&[("HMI", true)], false)));
        assert!(has_driver_entry(&driver_elf(
            &[("vk_icdGetInstanceProcAddr", true)],
            false
        )));
        assert!(has_driver_entry(&driver_elf(
            &[("vkGetInstanceProcAddr", true)],
            true
        )));
        // An imported (undefined) entry is not an export.
        assert!(!has_driver_entry(&driver_elf(&[("HMI", false)], false)));
        assert!(!has_driver_entry(&driver_elf(
            &[("some_other_symbol", true)],
            false
        )));
        assert!(!has_driver_entry(&elf_head(183, 2)));
        assert!(!has_driver_entry(&[0x7f, b'E', b'L']));
        // A table running past the file is refused, not followed.
        let mut cut = driver_elf(&[("HMI", true)], false);
        cut.truncate(120);
        assert!(!has_driver_entry(&cut));
    }

    #[test]
    fn a_bare_library_installs_under_a_synthesized_manifest() {
        let dir = scratch("raw");
        let library = dir.join("vulkan.mali.so");
        std::fs::write(&library, driver_elf(&[("HMI", true)], false)).unwrap();
        let dest = dir.join("gpu-drivers");
        let driver = install_raw_into(&library, "Mali driver", &dest).unwrap();
        assert_eq!(driver.meta.library_name, "vulkan.mali.so");
        // A HAL name every vendor ships under: no vendor guessed.
        assert_eq!(driver.meta.vendor, "");
        assert!(dest.join("Mali driver/vulkan.mali.so").is_file());
        assert_eq!(list_in(&dest).len(), 1);
        // A library with no driver entry is refused, and leaves nothing behind.
        let plain = dir.join("libplain.so");
        std::fs::write(&plain, driver_elf(&[("not_a_driver", true)], false)).unwrap();
        let error = install_raw_into(&plain, "Plain", &dest).expect_err("no driver entry");
        assert!(error.contains("exports no Vulkan driver entry"), "{error}");
        assert!(!dest.join("Plain").exists());
    }

    #[test]
    fn a_manifest_less_zip_installs_its_driver_library() {
        let dir = scratch("bare-zip");
        let package = dir.join("turnip.zip");
        let mut z = zip::ZipWriter::new(File::create(&package).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        z.start_file("libfoo.so", options).unwrap();
        z.write_all(&driver_elf(&[("helper", true)], false))
            .unwrap();
        z.start_file("vulkan.freedreno.so", options).unwrap();
        z.write_all(&driver_elf(&[("HMI", true)], false)).unwrap();
        z.finish().unwrap();
        let dest = dir.join("gpu-drivers");
        let driver = install_bare_zip_into(&package, "Turnip", &dest).unwrap();
        assert_eq!(driver.meta.library_name, "vulkan.freedreno.so");
        assert_eq!(driver.meta.vendor, "Mesa");
        assert!(dest.join("Turnip/libfoo.so").is_file());
        // Two libraries and no driver name among them: no guessing.
        let ambiguous = dir.join("ambiguous.zip");
        let mut z = zip::ZipWriter::new(File::create(&ambiguous).unwrap());
        z.start_file("one.so", options).unwrap();
        z.write_all(&driver_elf(&[("HMI", true)], false)).unwrap();
        z.start_file("two.so", options).unwrap();
        z.write_all(&driver_elf(&[("HMI", true)], false)).unwrap();
        z.finish().unwrap();
        assert!(install_bare_zip_into(&ambiguous, "Ambiguous", &dest).is_err());
    }

    #[test]
    fn a_package_whose_library_is_no_driver_is_rejected() {
        let dir = scratch("no-entry");
        let package = dir.join("fake.adpkg");
        driver_zip(&package, "", &driver_elf(&[("not_a_driver", true)], false));
        let dest = dir.join("gpu-drivers");
        let error = install_into(&package, "Fake", &dest).expect_err("no driver entry");
        assert!(error.contains("exports no Vulkan driver entry"), "{error}");
        assert!(!dest.join("Fake").exists());
    }

    #[test]
    fn the_gpus_driver_id_must_match_the_packages_vendor() {
        assert!(driver_matches("Mesa", 18)); // Turnip
        assert!(driver_matches("Mesa", 20)); // PanVK
        assert!(driver_matches("Mesa", 3)); // RADV
        assert!(!driver_matches("Mesa", 8)); // Qualcomm's stock driver answering instead
        assert!(driver_matches("Qualcomm", 8));
        assert!(!driver_matches("Qualcomm", 18));
        assert!(driver_matches("ARM", 9));
        assert!(!driver_matches("ARM", 20));
        // No ID reported, or a vendor naming none: nothing to check against.
        assert!(driver_matches("Mesa", 0));
        assert!(driver_matches("", 8));
        assert!(driver_matches("SomeVendor", 9));
    }

    #[test]
    fn bare_library_names_infer_only_unambiguous_vendors() {
        assert_eq!(infer_vendor("vulkan.turnip.so"), "Mesa");
        assert_eq!(infer_vendor("libvulkan_panfrost.so"), "Mesa");
        assert_eq!(infer_vendor("vulkan.radv.so"), "Mesa");
        // HAL names every vendor ships under: no guess, so no false rejection.
        assert_eq!(infer_vendor("vulkan.mali.so"), "");
        assert_eq!(infer_vendor("vulkan.adreno.so"), "");
        assert_eq!(infer_vendor("vulkan.ad07XX.so"), "");
    }

    #[test]
    fn a_failed_custom_vulkan_open_retries_the_system_driver_once() {
        assert!(retry_system_vulkan(true, true, false, true, false));
        // No custom driver, another API chosen, the software try, a non-Vulkan try, or
        // the retry already made: the ordinary backend search carries on.
        assert!(!retry_system_vulkan(false, true, false, true, false));
        assert!(!retry_system_vulkan(true, false, false, true, false));
        assert!(!retry_system_vulkan(true, true, true, true, false));
        assert!(!retry_system_vulkan(true, true, false, false, false));
        assert!(!retry_system_vulkan(true, true, false, true, true));
    }

    #[test]
    fn the_active_driver_label_names_what_the_gpu_reported() {
        let info = ActiveDriverInfo {
            id: "Turnip".into(),
            device_name: "Turnip Adreno (TM) 650".into(),
            driver_name: "turnip Mesa driver".into(),
            driver_info: "Mesa 25.0.7".into(),
            driver_id: 18,
            vendor_id: 0x5143,
            driver_version: 0,
            api_version: 0,
        };
        assert_eq!(info.driver_label(), "turnip Mesa driver Mesa 25.0.7");
        let silent = ActiveDriverInfo {
            driver_name: String::new(),
            driver_info: String::new(),
            ..info
        };
        assert_eq!(silent.driver_label(), "");
    }
}
