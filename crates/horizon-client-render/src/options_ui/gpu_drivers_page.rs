//! The GPU Drivers page's rows: the system driver or one installed driver, the readout
//! of the driver the GPU reported at this start, and why the chosen driver is not the
//! one playing when it was passed over.

use super::{Act, Row, button, tr};
use crate::text::Text;

/// The GPU Drivers page (Android arm64, #470): the system driver or one installed driver,
/// applied at the next start, the notice when a driver was set aside for crashing starts, and
/// Import... for a package.
pub(super) fn rows() -> Vec<Row> {
    let drivers = crate::gpu_drivers::list();
    let selected = crate::gpu_drivers::selected();
    let active = crate::gpu_drivers::active().map(|(id, _)| id.to_owned());
    let mut rows = vec![Row::Paragraph(
        tr("horizon.pages.gpu_drivers.warning").plain(),
    )];
    if let Some(notice) = crate::gpu_drivers::take_notice() {
        rows.push(Row::Paragraph(notice));
    }
    if let Some(id) = &active
        && let Some(driver) = drivers.iter().find(|d| &d.id == id)
    {
        rows.push(Row::Note(
            Text::translate(
                "horizon.pages.gpu_drivers.playing",
                &[Text::literal(driver.label())],
            )
            .plain(),
        ));
    }
    // What the GPU itself reported through the custom driver at this start (`probe`): the
    // readout that shows the driver is really the one answering Vulkan.
    if let Some(info) = crate::gpu_drivers::active_info() {
        if !info.device_name.is_empty() {
            rows.push(Row::Note(
                Text::translate(
                    "horizon.pages.gpu_drivers.active_device",
                    &[Text::literal(info.device_name.clone())],
                )
                .plain(),
            ));
        }
        let label = info.driver_label();
        if !label.is_empty() {
            rows.push(Row::Note(
                Text::translate(
                    "horizon.pages.gpu_drivers.active_driver",
                    &[Text::literal(label)],
                )
                .plain(),
            ));
        }
    }
    // The chosen driver passed over at this start (it failed to load, or the GPU reported
    // another driver): say why the system driver is playing, instead of offering a restart
    // into the same failure.
    let fell_back =
        crate::gpu_drivers::fallback().filter(|(fid, _)| selected.as_deref() == Some(*fid));
    if let Some((_, reason)) = fell_back {
        rows.push(Row::Warning(
            Text::translate(
                "horizon.pages.gpu_drivers.fallback",
                &[Text::literal(reason.to_owned())],
            )
            .plain(),
        ));
    }
    if selected != active && fell_back.is_none() {
        rows.push(Row::Note(tr("options.restartRequired").plain()));
        rows.push(Row::Buttons(
            button(
                0.0,
                0.0,
                310.0,
                tr("horizon.pages.gpu_drivers.restart"),
                Act::RestartGame,
            ),
            None,
        ));
    }
    let marked = |on: bool, name: String| if on { format!("> {name} <") } else { name };
    rows.push(Row::Buttons(
        button(
            0.0,
            0.0,
            310.0,
            Text::literal(marked(
                selected.is_none(),
                tr("horizon.pages.gpu_drivers.system").plain(),
            )),
            Act::PickGpuDriver(String::new()),
        ),
        None,
    ));
    for driver in &drivers {
        let on = selected.as_deref() == Some(driver.id.as_str());
        rows.push(Row::Buttons(
            button(
                0.0,
                0.0,
                150.0,
                Text::literal(marked(on, driver.label())),
                Act::PickGpuDriver(driver.id.clone()),
            ),
            Some(button(
                0.0,
                0.0,
                150.0,
                tr("horizon.pages.gpu_drivers.delete"),
                Act::DeleteGpuDriver(driver.id.clone()),
            )),
        ));
    }
    rows.push(Row::Buttons(
        button(
            0.0,
            0.0,
            310.0,
            tr("horizon.pages.gpu_drivers.import"),
            Act::ImportGpuDriver,
        ),
        None,
    ));
    if let Some(id) = &selected
        && let Some(driver) = drivers.iter().find(|d| &d.id == id)
        && !driver.meta.description.is_empty()
    {
        rows.push(Row::Paragraph(driver.meta.description.clone()));
    }
    rows
}
