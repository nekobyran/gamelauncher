//! Windows process-tree and main-window selection shared by the launcher and
//! runtime overlay. Mirrors `windows/runner/flutter_window.cpp` from the
//! Flutter client so child-process game launchers resolve the same window.

#![cfg(windows)]

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    mem::size_of,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
    System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
    UI::WindowsAndMessaging::{
        EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
        GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    },
};

pub fn build_process_tree(root_process_id: u32) -> HashSet<u32> {
    let mut process_ids = HashSet::new();
    if root_process_id == 0 {
        return process_ids;
    }
    process_ids.insert(root_process_id);
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() {
        return process_ids;
    }
    let mut relationships = Vec::new();
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    unsafe {
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                relationships.push((entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    let mut added = true;
    while added {
        added = false;
        for (child, parent) in &relationships {
            if process_ids.contains(parent) && process_ids.insert(*child) {
                added = true;
            }
        }
    }
    process_ids
}

pub fn live_descendant_process_ids(root_process_id: u32) -> Vec<u32> {
    build_process_tree(root_process_id)
        .into_iter()
        .filter(|process_id| *process_id != root_process_id)
        .collect()
}

pub fn find_main_window_for_process(
    process_id: u32,
    exclude_minimized: bool,
    original_client_areas: &HashMap<isize, i64>,
) -> Option<isize> {
    let process_ids = build_process_tree(process_id);
    find_window_in_set(&process_ids, exclude_minimized, original_client_areas)
}

pub fn find_exact_process_window(process_id: u32) -> Option<isize> {
    if process_id == 0 {
        return None;
    }
    let process_ids = HashSet::from([process_id]);
    find_window_in_set(&process_ids, false, &HashMap::new())
}

pub fn resolve_visible_runtime_process_id(root_process_id: u32) -> u32 {
    let Some(window) = find_main_window_for_process(root_process_id, false, &HashMap::new()) else {
        return 0;
    };
    let mut process_id = 0;
    unsafe {
        GetWindowThreadProcessId(window as HWND, &mut process_id);
    }
    process_id
}

pub fn resolve_runtime_process_id(root_process_id: u32) -> u32 {
    let visible = resolve_visible_runtime_process_id(root_process_id);
    if visible == 0 {
        root_process_id
    } else {
        visible
    }
}

pub fn window_process_id(window: isize) -> u32 {
    let mut process_id = 0;
    unsafe {
        GetWindowThreadProcessId(window as HWND, &mut process_id);
    }
    process_id
}

pub fn terminate_process_tree(root_process_id: u32) {
    if root_process_id == 0 || root_process_id == std::process::id() {
        return;
    }
    for process_id in build_process_tree(root_process_id) {
        if process_id == 0 || process_id == std::process::id() {
            continue;
        }
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, process_id);
            if !process.is_null() {
                let _ = TerminateProcess(process, 0);
                CloseHandle(process);
            }
        }
    }
}

fn find_window_in_set(
    process_ids: &HashSet<u32>,
    exclude_minimized: bool,
    original_client_areas: &HashMap<isize, i64>,
) -> Option<isize> {
    if process_ids.is_empty() {
        return None;
    }
    let mut context = FindWindowContext {
        process_ids,
        foreground: unsafe { GetForegroundWindow() },
        exclude_minimized,
        original_client_areas,
        best: None,
    };
    unsafe {
        EnumWindows(
            Some(find_main_window_proc),
            &mut context as *mut FindWindowContext as LPARAM,
        );
    }
    context.best.map(|candidate| candidate.hwnd)
}

struct FindWindowContext<'a> {
    process_ids: &'a HashSet<u32>,
    foreground: HWND,
    exclude_minimized: bool,
    original_client_areas: &'a HashMap<isize, i64>,
    best: Option<GameWindowCandidate>,
}

#[derive(Clone, Copy)]
struct GameWindowCandidate {
    hwnd: isize,
    client_area: i64,
    is_foreground: bool,
    main_window_score: i32,
}

fn is_cloaked_window(hwnd: HWND) -> bool {
    let mut cloaked = 0_u32;
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    result >= 0 && cloaked != 0
}

fn main_window_score(style: isize, extended_style: isize) -> i32 {
    let mut score = 0;
    if style & WS_CAPTION as isize != 0 {
        score += 2;
    }
    if style & WS_THICKFRAME as isize != 0 {
        score += 1;
    }
    if style & WS_SYSMENU as isize != 0 {
        score += 1;
    }
    if style & WS_MAXIMIZEBOX as isize != 0 {
        score += 1;
    }
    if extended_style & WS_EX_APPWINDOW as isize != 0 {
        score += 2;
    }
    if style & WS_POPUP as isize == 0 {
        score += 1;
    }
    score
}

fn client_area_class(mut area: i64) -> u32 {
    let mut class = 0;
    while area > 0 {
        area >>= 1;
        class += 1;
    }
    class
}

fn better_candidate(candidate: &GameWindowCandidate, current: &GameWindowCandidate) -> bool {
    match client_area_class(candidate.client_area).cmp(&client_area_class(current.client_area)) {
        Ordering::Greater => return true,
        Ordering::Less => return false,
        Ordering::Equal => {}
    }
    if candidate.is_foreground != current.is_foreground {
        return candidate.is_foreground;
    }
    if candidate.main_window_score != current.main_window_score {
        return candidate.main_window_score > current.main_window_score;
    }
    if candidate.client_area != current.client_area {
        return candidate.client_area > current.client_area;
    }
    (candidate.hwnd as usize) < (current.hwnd as usize)
}

unsafe extern "system" fn find_main_window_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let context = unsafe { &mut *(lparam as *mut FindWindowContext<'_>) };
    let mut window_process_id = 0_u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut window_process_id);
    }
    if !context.process_ids.contains(&window_process_id)
        || unsafe { IsWindowVisible(hwnd) } == 0
        || unsafe { !GetWindow(hwnd, GW_OWNER).is_null() }
        || (context.exclude_minimized && unsafe { IsIconic(hwnd) } != 0)
    {
        return 1;
    }
    let mut class_name = [0_u16; 128];
    let class_length =
        unsafe { GetClassNameW(hwnd, class_name.as_mut_ptr(), class_name.len() as i32) };
    if class_length > 0 {
        let class = String::from_utf16_lossy(&class_name[..class_length as usize]);
        if matches!(
            class.as_str(),
            "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS" | "PseudoConsoleWindow"
        ) {
            return 1;
        }
    }
    let extended_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if extended_style & WS_EX_TOOLWINDOW as isize != 0 || is_cloaked_window(hwnd) {
        return 1;
    }
    let mut client = windows_sys::Win32::Foundation::RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
        return 1;
    }
    let width = i64::from(client.right - client.left);
    let height = i64::from(client.bottom - client.top);
    if width <= 0 || height <= 0 {
        return 1;
    }
    let foreground_root = if context.foreground.is_null() {
        std::ptr::null_mut()
    } else {
        unsafe { GetAncestor(context.foreground, GA_ROOT) }
    };
    let handle = hwnd as isize;
    let selection_area = context
        .original_client_areas
        .get(&handle)
        .copied()
        .unwrap_or(width * height);
    let candidate = GameWindowCandidate {
        hwnd: handle,
        client_area: selection_area,
        is_foreground: hwnd == context.foreground || hwnd == foreground_root,
        main_window_score: main_window_score(
            unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) },
            extended_style,
        ),
    };
    if context
        .best
        .as_ref()
        .is_none_or(|current| better_candidate(&candidate, current))
    {
        context.best = Some(candidate);
    }
    1
}
