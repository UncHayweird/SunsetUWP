//! Device-removed reports (console port).
//!
//! [`enable`] switches on DRED (Device Removed Extended Data: auto-breadcrumbs, page
//! faults and breadcrumb context) before the first device exists. It runs on UWP, or
//! elsewhere when `HORIZON_DRED=1`. [`report`] returns the lines that explain a removed
//! device: `GetDeviceRemovedReason`, the command lists the GPU had not finished and the
//! page fault. [`adapter_memory`] describes the adapter's ids and memory.
//!
//! Lines are returned or printed with `eprintln!` (like `disk_cache` and `timing`), since
//! the console's output.txt only gets stderr, not this crate's `log` lines.

use alloc::{format, string::String, vec::Vec};

use windows::{
    core::{Interface as _, PCWSTR},
    Win32::{
        Foundation,
        Graphics::{Direct3D12, Dxgi},
    },
};

use super::{device_creation::DeviceFactory, D3D12Lib};

/// Command lists [`report`] describes at most.
const MAX_LISTS: usize = 8;
/// Allocations [`report`] names at most, for each of the existing and freed lists.
const MAX_ALLOCATIONS: usize = 5;
/// Nodes walked at most, in case a list is corrupt.
const MAX_NODES: usize = 4096;

/// Whether DRED is switched on: always on UWP, elsewhere with `HORIZON_DRED=1`.
/// Auto-breadcrumbs cost a little GPU time on every command list.
pub fn wanted() -> bool {
    cfg!(target_vendor = "uwp") || std::env::var_os("HORIZON_DRED").is_some_and(|v| v == "1")
}

/// Switches DRED on for devices created after this call, when [`wanted`]. Called by
/// `Instance::init` before adapter enumeration creates the first device.
pub(super) fn enable(lib: &D3D12Lib, factory: &DeviceFactory) {
    if !wanted() {
        return;
    }
    let settings = match factory {
        DeviceFactory::Independent(factory) => unsafe {
            factory
                .GetConfigurationInterface::<Direct3D12::ID3D12DeviceRemovedExtendedDataSettings>(
                    &Direct3D12::CLSID_D3D12DeviceRemovedExtendedData,
                )
        }
        .map_err(|e| e.code()),
        DeviceFactory::Legacy => lib.dred_settings(),
    };
    let settings = match settings {
        Ok(settings) => settings,
        Err(hr) => {
            std::eprintln!("dx12: DRED unavailable ({})", hresult_name(hr));
            return;
        }
    };
    unsafe {
        settings.SetAutoBreadcrumbsEnablement(Direct3D12::D3D12_DRED_ENABLEMENT_FORCED_ON);
        settings.SetPageFaultEnablement(Direct3D12::D3D12_DRED_ENABLEMENT_FORCED_ON);
    }
    let context = match settings.cast::<Direct3D12::ID3D12DeviceRemovedExtendedDataSettings1>() {
        Ok(settings1) => {
            unsafe {
                settings1
                    .SetBreadcrumbContextEnablement(Direct3D12::D3D12_DRED_ENABLEMENT_FORCED_ON)
            };
            ", breadcrumb context"
        }
        Err(_) => "",
    };
    std::eprintln!("dx12: DRED on (auto-breadcrumbs, page faults{context})");
}

/// The lines that explain why `device` was removed: the removal reason, the command
/// lists the GPU had not finished (with the operation in flight) and the page fault.
/// `what` names the moment, e.g. "the device-lost callback". Safe to call from a
/// device-lost callback: it only talks to D3D12, not to wgpu.
pub fn report(device: &Direct3D12::ID3D12Device, what: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let reason = match unsafe { device.GetDeviceRemovedReason() } {
        Ok(()) => Foundation::S_OK,
        Err(e) => e.code(),
    };
    lines.push(format!(
        "dx12: device removed ({what}): {}",
        hresult_name(reason)
    ));
    let dred = match device.cast::<Direct3D12::ID3D12DeviceRemovedExtendedData1>() {
        Ok(dred) => dred,
        Err(e) => {
            lines.push(format!(
                "dx12: no DRED data (DRED {}; {})",
                if wanted() { "was asked for" } else { "is off" },
                hresult_name(e.code())
            ));
            return lines;
        }
    };
    breadcrumbs(&dred, &mut lines);
    page_fault(&dred, &mut lines);
    lines
}

fn breadcrumbs(dred: &Direct3D12::ID3D12DeviceRemovedExtendedData1, lines: &mut Vec<String>) {
    let output = match unsafe { dred.GetAutoBreadcrumbsOutput1() } {
        Ok(output) => output,
        Err(e) => {
            lines.push(format!(
                "dx12: breadcrumbs unavailable ({})",
                hresult_name(e.code())
            ));
            return;
        }
    };
    let mut node = output.pHeadAutoBreadcrumbNode;
    let (mut total, mut unfinished) = (0usize, 0usize);
    while !node.is_null() && total < MAX_NODES {
        // Safety: DRED keeps the list alive while `dred` lives; every pointer is checked.
        let n = unsafe { &*node };
        total += 1;
        let count = n.BreadcrumbCount as usize;
        let done = match n.pLastBreadcrumbValue.is_null() {
            true => None,
            false => Some(unsafe { *n.pLastBreadcrumbValue } as usize),
        };
        if done.is_none_or(|done| done < count) {
            unfinished += 1;
            if unfinished <= MAX_LISTS {
                lines.push(describe_list(n, count, done));
            }
        }
        node = n.pNext;
    }
    match (total, unfinished) {
        (0, _) => lines.push("dx12: breadcrumbs: no command lists recorded".into()),
        (total, 0) => lines.push(format!(
            "dx12: breadcrumbs: all {total} recorded command lists finished"
        )),
        (total, unfinished) if unfinished > MAX_LISTS => lines.push(format!(
            "dx12: breadcrumbs: {unfinished} of {total} command lists unfinished ({} not shown)",
            unfinished - MAX_LISTS
        )),
        _ => {}
    }
}

fn describe_list(
    n: &Direct3D12::D3D12_AUTO_BREADCRUMB_NODE1,
    count: usize,
    done: Option<usize>,
) -> String {
    let queue = name(n.pCommandQueueDebugNameW, n.pCommandQueueDebugNameA);
    let list = name(n.pCommandListDebugNameW, n.pCommandListDebugNameA);
    let history: &[Direct3D12::D3D12_AUTO_BREADCRUMB_OP] =
        match n.pCommandHistory.is_null() || count == 0 {
            true => &[],
            // Safety: DRED's history holds `BreadcrumbCount` operations.
            false => unsafe { core::slice::from_raw_parts(n.pCommandHistory, count) },
        };
    let Some(done) = done else {
        return format!("dx12: breadcrumbs: queue \"{queue}\" list \"{list}\": {count} operations, progress unknown");
    };
    let mut text =
        format!("dx12: breadcrumbs: queue \"{queue}\" list \"{list}\": {done} of {count} done");
    let end = done.min(history.len());
    let before: Vec<&str> = history[end.saturating_sub(2)..end]
        .iter()
        .map(|op| op_name(*op))
        .collect();
    if !before.is_empty() {
        text.push_str(&format!("; last done {}", before.join(", ")));
    }
    if let Some(op) = history.get(done) {
        text.push_str(&format!("; in flight {}", op_name(*op)));
        if let Some(context) = context_at(n, done) {
            text.push_str(&format!(" (\"{context}\")"));
        }
    }
    if let Some(op) = history.get(done + 1) {
        text.push_str(&format!("; next {}", op_name(*op)));
    }
    text
}

/// The breadcrumb context string recorded at operation `index`, if any.
fn context_at(n: &Direct3D12::D3D12_AUTO_BREADCRUMB_NODE1, index: usize) -> Option<String> {
    if n.pBreadcrumbContexts.is_null() || n.BreadcrumbContextsCount == 0 {
        return None;
    }
    // Safety: DRED's context array holds `BreadcrumbContextsCount` entries.
    let contexts = unsafe {
        core::slice::from_raw_parts(n.pBreadcrumbContexts, n.BreadcrumbContextsCount as usize)
    };
    let context = contexts
        .iter()
        .find(|c| c.BreadcrumbIndex as usize == index)?;
    wide(context.pContextString)
}

fn page_fault(dred: &Direct3D12::ID3D12DeviceRemovedExtendedData1, lines: &mut Vec<String>) {
    let output = match unsafe { dred.GetPageFaultAllocationOutput1() } {
        Ok(output) => output,
        Err(e) => {
            lines.push(format!(
                "dx12: page fault data unavailable ({})",
                hresult_name(e.code())
            ));
            return;
        }
    };
    if output.PageFaultVA == 0
        && output.pHeadExistingAllocationNode.is_null()
        && output.pHeadRecentFreedAllocationNode.is_null()
    {
        lines.push("dx12: no page fault recorded".into());
        return;
    }
    lines.push(format!(
        "dx12: page fault at VA {:#x}; existing: {}; recently freed: {}",
        output.PageFaultVA,
        allocations(output.pHeadExistingAllocationNode),
        allocations(output.pHeadRecentFreedAllocationNode)
    ));
}

fn allocations(mut node: *const Direct3D12::D3D12_DRED_ALLOCATION_NODE1) -> String {
    let mut names = Vec::new();
    let mut total = 0usize;
    while !node.is_null() && total < MAX_NODES {
        // Safety: DRED keeps the list alive while its interface lives.
        let n = unsafe { &*node };
        total += 1;
        if names.len() < MAX_ALLOCATIONS {
            names.push(format!(
                "\"{}\" (type {})",
                name(n.ObjectNameW, n.ObjectNameA),
                n.AllocationType.0
            ));
        }
        node = n.pNext;
    }
    match total {
        0 => "none".into(),
        total if total > names.len() => {
            format!("{} and {} more", names.join(", "), total - names.len())
        }
        _ => names.join(", "),
    }
}

/// A DRED object name: the wide one, else the narrow one, else "unnamed".
fn name(wide_name: PCWSTR, narrow: *const u8) -> String {
    if let Some(name) = wide(wide_name) {
        return name;
    }
    if !narrow.is_null() {
        // Safety: DRED's narrow names end in a NUL.
        let name = unsafe { core::ffi::CStr::from_ptr(narrow.cast()) };
        let name = name.to_string_lossy();
        if !name.is_empty() {
            return name.into_owned();
        }
    }
    "unnamed".into()
}

fn wide(text: PCWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // Safety: DRED's wide strings end in a NUL.
    let text = unsafe { text.to_string() }.ok()?;
    (!text.is_empty()).then_some(text)
}

/// An HRESULT with its DXGI name, e.g. `DXGI_ERROR_DEVICE_HUNG (0x887A0006)`.
pub fn hresult_name(hr: windows::core::HRESULT) -> String {
    let name = match hr {
        Foundation::S_OK => "S_OK",
        Dxgi::DXGI_ERROR_DEVICE_HUNG => "DXGI_ERROR_DEVICE_HUNG",
        Dxgi::DXGI_ERROR_DEVICE_RESET => "DXGI_ERROR_DEVICE_RESET",
        Dxgi::DXGI_ERROR_DEVICE_REMOVED => "DXGI_ERROR_DEVICE_REMOVED",
        Dxgi::DXGI_ERROR_DRIVER_INTERNAL_ERROR => "DXGI_ERROR_DRIVER_INTERNAL_ERROR",
        Dxgi::DXGI_ERROR_INVALID_CALL => "DXGI_ERROR_INVALID_CALL",
        Dxgi::DXGI_ERROR_SDK_COMPONENT_MISSING => "DXGI_ERROR_SDK_COMPONENT_MISSING",
        Foundation::E_OUTOFMEMORY => "E_OUTOFMEMORY",
        Foundation::E_NOINTERFACE => "E_NOINTERFACE",
        Foundation::E_NOTIMPL => "E_NOTIMPL",
        Foundation::E_INVALIDARG => "E_INVALIDARG",
        Foundation::E_FAIL => "E_FAIL",
        _ => return format!("{:#010X}", hr.0 as u32),
    };
    format!("{name} ({:#010X})", hr.0 as u32)
}

fn op_name(op: Direct3D12::D3D12_AUTO_BREADCRUMB_OP) -> &'static str {
    use Direct3D12 as D;
    match op {
        D::D3D12_AUTO_BREADCRUMB_OP_SETMARKER => "SetMarker",
        D::D3D12_AUTO_BREADCRUMB_OP_BEGINEVENT => "BeginEvent",
        D::D3D12_AUTO_BREADCRUMB_OP_ENDEVENT => "EndEvent",
        D::D3D12_AUTO_BREADCRUMB_OP_DRAWINSTANCED => "DrawInstanced",
        D::D3D12_AUTO_BREADCRUMB_OP_DRAWINDEXEDINSTANCED => "DrawIndexedInstanced",
        D::D3D12_AUTO_BREADCRUMB_OP_EXECUTEINDIRECT => "ExecuteIndirect",
        D::D3D12_AUTO_BREADCRUMB_OP_DISPATCH => "Dispatch",
        D::D3D12_AUTO_BREADCRUMB_OP_COPYBUFFERREGION => "CopyBufferRegion",
        D::D3D12_AUTO_BREADCRUMB_OP_COPYTEXTUREREGION => "CopyTextureRegion",
        D::D3D12_AUTO_BREADCRUMB_OP_COPYRESOURCE => "CopyResource",
        D::D3D12_AUTO_BREADCRUMB_OP_COPYTILES => "CopyTiles",
        D::D3D12_AUTO_BREADCRUMB_OP_RESOLVESUBRESOURCE => "ResolveSubresource",
        D::D3D12_AUTO_BREADCRUMB_OP_CLEARRENDERTARGETVIEW => "ClearRenderTargetView",
        D::D3D12_AUTO_BREADCRUMB_OP_CLEARUNORDEREDACCESSVIEW => "ClearUnorderedAccessView",
        D::D3D12_AUTO_BREADCRUMB_OP_CLEARDEPTHSTENCILVIEW => "ClearDepthStencilView",
        D::D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER => "ResourceBarrier",
        D::D3D12_AUTO_BREADCRUMB_OP_EXECUTEBUNDLE => "ExecuteBundle",
        D::D3D12_AUTO_BREADCRUMB_OP_PRESENT => "Present",
        D::D3D12_AUTO_BREADCRUMB_OP_RESOLVEQUERYDATA => "ResolveQueryData",
        D::D3D12_AUTO_BREADCRUMB_OP_BEGINSUBMISSION => "BeginSubmission",
        D::D3D12_AUTO_BREADCRUMB_OP_ENDSUBMISSION => "EndSubmission",
        D::D3D12_AUTO_BREADCRUMB_OP_ATOMICCOPYBUFFERUINT => "AtomicCopyBufferUINT",
        D::D3D12_AUTO_BREADCRUMB_OP_ATOMICCOPYBUFFERUINT64 => "AtomicCopyBufferUINT64",
        D::D3D12_AUTO_BREADCRUMB_OP_RESOLVESUBRESOURCEREGION => "ResolveSubresourceRegion",
        D::D3D12_AUTO_BREADCRUMB_OP_WRITEBUFFERIMMEDIATE => "WriteBufferImmediate",
        D::D3D12_AUTO_BREADCRUMB_OP_SETPIPELINESTATE1 => "SetPipelineState1",
        D::D3D12_AUTO_BREADCRUMB_OP_DISPATCHRAYS => "DispatchRays",
        D::D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH => "DispatchMesh",
        D::D3D12_AUTO_BREADCRUMB_OP_BARRIER => "Barrier",
        D::D3D12_AUTO_BREADCRUMB_OP_BEGIN_COMMAND_LIST => "BeginCommandList",
        _ => "another operation",
    }
}

/// The adapter's ids and memory, e.g. `subsystem 0x..., revision 0; dedicated video
/// memory 1024 MiB, dedicated system memory 0 MiB, shared system memory 8192 MiB;
/// budget 5120 MiB, in use 12 MiB`. `None` if DXGI can't describe the adapter.
pub fn adapter_memory(adapter: &super::Adapter) -> Option<String> {
    const MIB: u64 = 1024 * 1024;
    let raw = adapter.raw_adapter();
    let desc = unsafe { raw.GetDesc2() }.ok()?;
    let mut text = format!(
        "subsystem {:#010x}, revision {}; dedicated video memory {} MiB, dedicated system \
         memory {} MiB, shared system memory {} MiB",
        desc.SubSysId,
        desc.Revision,
        desc.DedicatedVideoMemory as u64 / MIB,
        desc.DedicatedSystemMemory as u64 / MIB,
        desc.SharedSystemMemory as u64 / MIB,
    );
    let mut info = Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    match unsafe { raw.QueryVideoMemoryInfo(0, Dxgi::DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) } {
        Ok(()) => text.push_str(&format!(
            "; budget {} MiB, in use {} MiB",
            info.Budget / MIB,
            info.CurrentUsage / MIB
        )),
        Err(e) => text.push_str(&format!("; budget unknown ({})", hresult_name(e.code()))),
    }
    Some(text)
}

/// Prints a failed D3D12/DXGI call to stderr on UWP (output.txt on the console), at
/// most 32 times per process, since every call fails once the device is gone.
pub(crate) fn print_failure(description: &str, err: &windows::core::Error) {
    use core::sync::atomic::{AtomicU32, Ordering};
    const MAX: u32 = 32;
    static PRINTED: AtomicU32 = AtomicU32::new(0);
    if !cfg!(target_vendor = "uwp") {
        return;
    }
    match PRINTED.fetch_add(1, Ordering::Relaxed) {
        n if n < MAX => {
            std::eprintln!(
                "dx12: {description} failed: {} {err}",
                hresult_name(err.code())
            )
        }
        MAX => std::eprintln!("dx12: further failed calls are not shown"),
        _ => {}
    }
}
