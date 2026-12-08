# Custom GPU drivers (Android)

Starling can run on a Vulkan driver you supply instead of the phone's system driver:
Turnip for Adreno, PanVK or another Mali driver, RADV for Xclipse, and other ARM64
Vulkan drivers. This is for phones whose stock driver is slow, buggy, or missing a
Vulkan feature the game wants. It is off until you pick a driver, and the system driver
is always one pick away.

Custom drivers load through libadrenotools (`third_party/libadrenotools`), which hands
the renderer a libvulkan whose driver is the one you chose; the Android loader still
provides surfaces and swapchains, so presentation works as with the system driver.
ARM64 phones only: the hook libraries ship in the arm64-v8a APK.

## Picking a driver

**Options → Video Settings → GPU Drivers** lists **System Default** and every installed
driver. Pick one, then **Restart Now**: a driver is chosen before Vulkan starts, so it
applies at the next start, never mid-game.

**Import...** opens the file picker. Opening a driver file with Starling from a file
manager works too. Starling takes:

- **A driver package** (`.adpkg` or `.zip`) with a `meta.json` at its root or one folder
  down — the AdrenoTools package format. `meta.json` names the driver library and
  describes the package:

  | Field | Meaning |
  | --- | --- |
  | `name` | The name the list shows |
  | `description` | Extra detail, shown under the list |
  | `author` | The package author |
  | `packageVersion` | The package revision |
  | `vendor` | `Mesa`, `Qualcomm`, `ARM`, or another vendor name |
  | `driverVersion` | The driver version, shown beside the name |
  | `minApi` | The lowest Android API level the driver needs |
  | `libraryName` | The driver library in the package, e.g. `vulkan.ad07XX.so` |

  Every library the driver needs ships in the same package; files install flat, by
  file name.
- **A `.zip` holding the driver library** without a `meta.json`: a `vulkan.*.so` or
  `libvulkan*.so` entry, or the archive's only `.so`. Starling writes the manifest
  itself from the file's name.
- **The bare `.so` library** — the form Mali drivers are usually shared in.

Whatever the form, the library must be an ARM64 ELF that exports a Vulkan driver entry
point (`HMI`, `vk_icdGetInstanceProcAddr`, or `vkGetInstanceProcAddr`); anything else
is refused at import with the reason. Installed drivers live in the app's own files
(`gpu-drivers/`), never on shared storage: Android will not load a library another app
could have changed. **Delete** removes one; deleting the chosen driver returns the
next start to the system driver.

## Checking the driver is really running

A driver that loaded is not yet a driver that answers. At each start, before the
renderer is made, Starling asks the GPU who it is through the chosen driver's own
Vulkan entry points: it makes a throwaway instance, enumerates the physical devices,
and reads the driver properties (`VkPhysicalDeviceDriverProperties`). The GPU Drivers
page shows the answer — the GPU and the driver name and version the hardware reported —
beside "Playing with". The same line is in the log (`custom GPU driver ...: GPU ...
reports driver ...`) and in crash reports.

If the answer is not the chosen driver — the hook fell back to the system driver, the
driver reports no devices, or it cannot create an instance — Starling plays on the
system driver and the page says why ("The selected driver could not be used (...)").
A driver whose starts keep dying before the first frame is set aside after two tries,
with a notice on the page, and the system driver plays.

## Safety

A custom driver is native code running with all of Starling's permissions. Only
install drivers from sources you trust; Starling never downloads one for you. A driver
built for another GPU, or for a newer Android than the phone runs (`minApi`), fails
back to the system driver rather than crashing the game — but a driver that crashes
the GPU can still take the game with it. If that happens twice before the first
frame, Starling sets it aside by itself; otherwise pick **System Default** and
restart.
