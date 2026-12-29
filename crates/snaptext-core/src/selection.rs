use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SelectionEvent {
    pub text: String,
    pub app_bundle_id: Option<String>,
}

#[derive(Debug, Default)]
pub struct SelectionWatcher;

#[cfg(any(target_os = "windows", test))]
const WINDOWS_CF_TEXT: u32 = 1;
#[cfg(any(target_os = "windows", test))]
const WINDOWS_CF_UNICODETEXT: u32 = 13;
#[cfg(any(target_os = "windows", test))]
const WINDOWS_CF_LOCALE: u32 = 16;

/// Returns whether a Windows clipboard format can be restored as plain text.
#[cfg(any(target_os = "windows", test))]
fn is_restorable_windows_clipboard_format(format: u32) -> bool {
    matches!(
        format,
        WINDOWS_CF_TEXT | WINDOWS_CF_UNICODETEXT | WINDOWS_CF_LOCALE
    )
}

/// Selects how the Windows Ctrl+C fallback can observe clipboard changes safely.
#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowsClipboardProbeStrategy {
    /// Clears the temporary marker after probing an initially empty clipboard.
    RestoreEmpty,
    /// Restores the original Unicode text after the selection probe completes.
    RestorePlainText,
    /// Watches for a normal Ctrl+C update without pre-clearing opaque formats.
    ObserveSequence,
}

/// Uses marker-and-restore only when every current clipboard format is reproducible.
#[cfg(any(target_os = "windows", test))]
fn windows_clipboard_probe_strategy(formats: &[u32]) -> WindowsClipboardProbeStrategy {
    if formats.is_empty() {
        return WindowsClipboardProbeStrategy::RestoreEmpty;
    }
    if formats.contains(&WINDOWS_CF_UNICODETEXT)
        && formats
            .iter()
            .all(|format| is_restorable_windows_clipboard_format(*format))
    {
        return WindowsClipboardProbeStrategy::RestorePlainText;
    }
    WindowsClipboardProbeStrategy::ObserveSequence
}

impl SelectionWatcher {
    pub fn new() -> Result<Self> {
        Ok(Self)
    }

    /// 静默读取当前选区，供无需弹出系统授权窗口的调用方使用。
    pub async fn current_selection(&self) -> Result<Option<SelectionEvent>> {
        current_selection_impl()
    }

    /// 用户主动触发划词时，针对同一个前台应用请求权限并读取选区。
    pub async fn current_selection_with_prompt(&self) -> Result<Option<SelectionEvent>> {
        #[cfg(target_os = "macos")]
        return macos::current_selection(true);

        #[cfg(not(target_os = "macos"))]
        self.current_selection().await
    }
}

/// macOS 的常规读取只检查授权状态。
#[cfg(target_os = "macos")]
fn current_selection_impl() -> Result<Option<SelectionEvent>> {
    macos::current_selection(false)
}

#[cfg(target_os = "linux")]
fn current_selection_impl() -> Result<Option<SelectionEvent>> {
    linux::current_selection()
}

#[cfg(target_os = "windows")]
fn current_selection_impl() -> Result<Option<SelectionEvent>> {
    windows::current_selection()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn current_selection_impl() -> Result<Option<SelectionEvent>> {
    Ok(None)
}

#[cfg(target_os = "macos")]
pub fn selection_permission_status() -> &'static str {
    macos::selection_permission_status()
}

#[cfg(target_os = "macos")]
pub fn ensure_selection_permission() -> Result<()> {
    macos::ensure_selection_permission()
}

#[cfg(not(target_os = "macos"))]
pub fn selection_permission_status() -> &'static str {
    "available"
}

#[cfg(not(target_os = "macos"))]
pub fn ensure_selection_permission() -> Result<()> {
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
fn selection_event_from_text(
    text: impl AsRef<str>,
    app_bundle_id: Option<String>,
) -> Option<SelectionEvent> {
    let text = normalize_selection_text(text);
    (!text.is_empty()).then_some(SelectionEvent {
        text,
        app_bundle_id,
    })
}

pub fn normalize_selection_text(text: impl AsRef<str>) -> String {
    let normalized = text
        .as_ref()
        .replace('\0', "")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = Vec::new();
    let mut previous_blank = true;

    for line in normalized.lines().map(str::trim) {
        if line.is_empty() {
            if !previous_blank {
                lines.push(String::new());
            }
            previous_blank = true;
        } else {
            lines.push(line.to_owned());
            previous_blank = false;
        }
    }

    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }

    lines.join("\n")
}

pub fn looks_like_garbled_selection(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return false;
    }

    let visible_chars = text.chars().filter(|ch| !ch.is_whitespace()).count();
    if visible_chars < 4 {
        return false;
    }

    let longest_replacement_run = longest_placeholder_run(text);
    if longest_replacement_run >= 4 {
        return true;
    }
    if looks_like_mojibake_selection(text, visible_chars) {
        return true;
    }

    let replacement_marks = text.chars().filter(|ch| *ch == '?' || *ch == '�').count();
    let alphanumeric_chars = text.chars().filter(|ch| ch.is_alphanumeric()).count();
    let cjk_chars = text
        .chars()
        .filter(|ch| {
            matches!(
                *ch as u32,
                0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
            )
        })
        .count();

    // Some macOS selection providers degrade non-Latin text to placeholder
    // question marks. Reject only placeholder-heavy text so normal English
    // questions like "what??? really?" remain valid selections.
    replacement_marks >= 3
        && replacement_marks * 3 >= visible_chars
        && replacement_marks > alphanumeric_chars + cjk_chars
}

fn looks_like_mojibake_selection(text: &str, visible_chars: usize) -> bool {
    let c1_controls = text
        .chars()
        .filter(|ch| matches!(*ch as u32, 0x80..=0x9F))
        .count();
    if c1_controls > 0 {
        return true;
    }

    let mojibake_markers = text
        .chars()
        .filter(|ch| {
            matches!(
                ch,
                'Ã' | 'Â' | 'â' | '€' | '™' | 'œ' | 'ä' | 'å' | 'æ' | 'è' | 'é'
            )
        })
        .count();
    if mojibake_markers < 3 {
        return false;
    }

    let cjk_chars = text
        .chars()
        .filter(|ch| {
            matches!(
                *ch as u32,
                0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
            )
        })
        .count();

    // UTF-8 text decoded as Latin-1 or Windows-1252 commonly shows dense runs
    // like "ä¸­æ–‡". Require marker-heavy text and no real CJK to avoid
    // rejecting normal European-language selections.
    cjk_chars == 0 && mojibake_markers * 4 >= visible_chars
}

fn longest_placeholder_run(text: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in text.chars() {
        if ch == '?' || ch == '�' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{ptr, thread, time::Duration};

    use core_foundation::{
        base::{CFType, TCFType},
        boolean::CFBoolean,
        bundle::{CFBundle, CFBundleGetDataPointerForName},
        dictionary::CFDictionary,
        string::CFString,
    };
    use core_foundation_sys::{
        base::{CFRange, CFRelease, CFTypeID, CFTypeRef},
        dictionary::CFDictionaryRef,
        string::CFStringRef,
    };
    use objc2::{rc::Retained, runtime::ProtocolObject};
    use objc2_app_kit::{
        NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting,
        NSRunningApplication, NSWorkspace,
    };
    use objc2_foundation::NSArray;

    use super::{SelectionEvent, looks_like_garbled_selection, selection_event_from_text};
    use crate::{Error, Result};

    type AXUIElementRef = *const core::ffi::c_void;
    type CGEventRef = *mut core::ffi::c_void;
    type CGEventSourceRef = *mut core::ffi::c_void;
    type CGEventFlags = u64;
    type CGEventSourceStateID = i32;
    type CGEventTapLocation = u32;
    type CGKeyCode = u16;
    type AXError = i32;
    type Boolean = u8;

    const K_AX_ERROR_SUCCESS: AXError = 0;
    const K_AX_ERROR_API_DISABLED: AXError = -25211;
    const K_AX_ERROR_NO_VALUE: AXError = -25212;
    const K_AX_ERROR_ATTRIBUTE_UNSUPPORTED: AXError = -25205;
    const K_AX_VALUE_TYPE_CF_RANGE: u32 = 4;
    const AX_MESSAGING_TIMEOUT_SECONDS: f32 = 0.15;
    const K_CG_EVENT_SOURCE_STATE_PRIVATE: CGEventSourceStateID = -1;
    const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: CGEventSourceStateID = 1;
    const K_CG_HID_EVENT_TAP: CGEventTapLocation = 0;
    const K_CG_EVENT_FLAG_MASK_SHIFT: CGEventFlags = 1 << 17;
    const K_CG_EVENT_FLAG_MASK_CONTROL: CGEventFlags = 1 << 18;
    const K_CG_EVENT_FLAG_MASK_ALTERNATE: CGEventFlags = 1 << 19;
    const K_CG_EVENT_FLAG_MASK_COMMAND: CGEventFlags = 1 << 20;
    const ACTIVE_HOTKEY_MODIFIER_MASK: CGEventFlags = K_CG_EVENT_FLAG_MASK_SHIFT
        | K_CG_EVENT_FLAG_MASK_CONTROL
        | K_CG_EVENT_FLAG_MASK_ALTERNATE
        | K_CG_EVENT_FLAG_MASK_COMMAND;
    const CLIPBOARD_COPY_POLL_MS: u64 = 20;
    const CLIPBOARD_COPY_POLL_COUNT: usize = 15;
    const HOTKEY_MODIFIER_RELEASE_SETTLE_MS: u64 = 40;
    const HOTKEY_MODIFIER_RELEASE_ATTEMPTS: usize = 30;
    const ACCESSIBILITY_PERMISSION_REQUIRED: &str =
        "Accessibility permission is required before reading selected text";
    const KEY_CODE_C: CGKeyCode = 8;

    enum AccessibilitySelection {
        /// 聚焦控件明确报告选区为空，只有插入光标。
        Empty,
        /// 已通过乱码检查的原生选区，可直接使用。
        Text(SelectionEvent),
        /// 聚焦控件没有提供可用的选区信息。
        Unavailable,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        /// 指示系统是否在缺少授权时提示用户。
        static kAXTrustedCheckOptionPrompt: CFStringRef;
        /// 检查当前进程能否访问指定应用，授权提示由系统异步显示。
        fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> Boolean;
        /// 为指定进程创建辅助功能对象。
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        /// 限制单个辅助功能对象的查询等待时间。
        fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, seconds: f32) -> AXError;
        fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> AXError;
        /// 返回系统辅助功能属性值的 Core Foundation 类型标识。
        fn AXValueGetTypeID() -> CFTypeID;
        /// 将包装在辅助功能属性值中的结构体写入输出指针。
        fn AXValueGetValue(
            value: CFTypeRef,
            value_type: u32,
            output: *mut core::ffi::c_void,
        ) -> Boolean;
        fn CGEventSourceCreate(state_id: CGEventSourceStateID) -> CGEventSourceRef;
        fn CGEventCreateKeyboardEvent(
            source: CGEventSourceRef,
            virtual_key: CGKeyCode,
            key_down: bool,
        ) -> CGEventRef;
        fn CGEventSourceFlagsState(state_id: CGEventSourceStateID) -> CGEventFlags;
        fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
        fn CGEventPost(tap: CGEventTapLocation, event: CGEventRef);
    }

    /// 先固定划词的目标应用，避免系统授权弹窗改变前台应用后读到其他选区。
    pub fn current_selection(prompt: bool) -> Result<Option<SelectionEvent>> {
        let Some(application) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return Ok(None);
        };
        let app_bundle_id = application_bundle_id(&application);
        ensure_accessibility_permission(app_bundle_id.as_deref(), prompt)?;
        let accessibility_selection =
            current_accessibility_selection(application.processIdentifier(), app_bundle_id.clone());

        selection_with_clipboard_fallback(accessibility_selection, || {
            current_clipboard_selection(&application, app_bundle_id)
        })
    }

    /// 优先使用有效的辅助功能选区，仅在控件未提供文本时尝试复制。
    fn selection_with_clipboard_fallback(
        accessibility_selection: Result<AccessibilitySelection>,
        read_clipboard_selection: impl FnOnce() -> Result<Option<SelectionEvent>>,
    ) -> Result<Option<SelectionEvent>> {
        match accessibility_selection {
            Ok(AccessibilitySelection::Text(event)) => Ok(Some(event)),
            Ok(AccessibilitySelection::Empty) => Ok(None),
            Ok(AccessibilitySelection::Unavailable) => read_clipboard_selection(),
            Err(Error::Selection(reason)) if reason == ACCESSIBILITY_PERMISSION_REQUIRED => {
                Err(Error::Selection(reason))
            }
            // 部分应用对不支持的属性返回通用错误，复制也无结果时保留原始诊断。
            Err(error) => match read_clipboard_selection()? {
                Some(selection) => Ok(Some(selection)),
                None => Err(error),
            },
        }
    }

    /// 获取用于系统授权和选区来源记录的应用标识符。
    fn application_bundle_id(application: &NSRunningApplication) -> Option<String> {
        application
            .bundleIdentifier()
            .map(|identifier| identifier.to_string())
            .filter(|identifier| !identifier.is_empty())
    }

    /// 独立检查权限时，按当前前台应用确定授权范围。
    fn check_frontmost_permission(prompt: bool) -> Result<()> {
        let bundle_id = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .as_deref()
            .and_then(application_bundle_id);
        ensure_accessibility_permission(bundle_id.as_deref(), prompt)
    }

    /// 静默检查当前应用的划词权限。
    pub fn selection_permission_status() -> &'static str {
        if check_frontmost_permission(false).is_ok() {
            "authorized"
        } else {
            "requires_accessibility_permission"
        }
    }

    /// 独立请求权限的调用方同样只针对当前前台应用。
    pub fn ensure_selection_permission() -> Result<()> {
        check_frontmost_permission(true)
    }

    /// 按需读取 macOS 27.3 引入的常量，使旧系统和旧 SDK 仍可加载程序。
    fn accessibility_target_key() -> Option<CFString> {
        let framework =
            CFBundle::bundle_with_identifier(CFString::new("com.apple.ApplicationServices"))?;
        let symbol = CFString::new("kAXTrustedCheckOptionTargetBundleIdentifier");
        // 该符号指向系统持有的 CFStringRef，旧版框架找不到符号时返回空指针。
        let address = unsafe {
            CFBundleGetDataPointerForName(
                framework.as_concrete_TypeRef(),
                symbol.as_concrete_TypeRef(),
            )
        };
        let key = unsafe { address.cast::<CFStringRef>().as_ref() }?;
        Some(unsafe { CFString::wrap_under_get_rule(*key) })
    }

    /// 支持按应用授权时若缺少目标，只静默检查，避免请求整台 Mac 的控制权。
    fn accessibility_options(
        target_key: Option<CFString>,
        bundle_id: Option<&str>,
        prompt: bool,
    ) -> CFDictionary<CFString, CFType> {
        let prompt = prompt && (target_key.is_none() || bundle_id.is_some());
        let prompt_key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
        let mut options = vec![(prompt_key, CFBoolean::from(prompt).into_CFType())];
        if let Some((key, identifier)) = target_key.zip(bundle_id) {
            options.push((key, CFString::new(identifier).into_CFType()));
        }
        CFDictionary::from_CFType_pairs(&options)
    }

    /// 每次划词重新检查授权，异步授权完成后可直接重试。
    fn ensure_accessibility_permission(bundle_id: Option<&str>, prompt: bool) -> Result<()> {
        // 系统的目标应用列表会禁用发起请求的应用自身。
        let own_bundle = application_bundle_id(&NSRunningApplication::currentApplication());
        let target = bundle_id.filter(|id| Some(*id) != own_bundle.as_deref());
        let options = accessibility_options(accessibility_target_key(), target, prompt);
        if unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) } != 0 {
            return Ok(());
        }
        Err(Error::Selection(
            ACCESSIBILITY_PERMISSION_REQUIRED.to_owned(),
        ))
    }

    /// 读取聚焦控件的选区，并区分明确的空选区与 API 未提供文本。
    fn current_accessibility_selection(
        app_pid: i32,
        app_bundle_id: Option<String>,
    ) -> Result<AccessibilitySelection> {
        let application = unsafe { AXUIElementCreateApplication(app_pid) };
        if application.is_null() {
            return Err(Error::Selection(
                "failed to create macOS accessibility application object".to_owned(),
            ));
        }
        let application = unsafe { CFType::wrap_under_create_rule(application) };

        let Some(focused) = copy_attribute_value(application.as_CFTypeRef(), "AXFocusedUIElement")?
        else {
            return Ok(AccessibilitySelection::Unavailable);
        };
        let focused_element = focused.as_CFTypeRef();
        let Some(selected_text) = copy_attribute_value(focused_element, "AXSelectedText")?
            .and_then(CFType::downcast_into::<CFString>)
        else {
            return Ok(AccessibilitySelection::Unavailable);
        };

        if selected_text.char_len() == 0 {
            let selected_range = copy_attribute_value(focused_element, "AXSelectedTextRange")?;
            return Ok(match selected_range {
                Some(range) if is_collapsed_selection_range(&range) => {
                    AccessibilitySelection::Empty
                }
                _ => AccessibilitySelection::Unavailable,
            });
        }

        let Some(event) = selection_event_from_text(selected_text.to_string(), app_bundle_id)
        else {
            return Ok(AccessibilitySelection::Unavailable);
        };
        if looks_like_garbled_selection(&event.text) {
            tracing::debug!("macOS Accessibility selected text looked garbled");
            return Ok(AccessibilitySelection::Unavailable);
        }
        Ok(AccessibilitySelection::Text(event))
    }

    /// 验证属性值确实表示文档内长度为零的光标位置。
    fn is_collapsed_selection_range(value: &CFType) -> bool {
        if value.type_of() != unsafe { AXValueGetTypeID() } {
            return false;
        }
        let mut range = CFRange {
            location: 0,
            length: 0,
        };
        let decoded = unsafe {
            AXValueGetValue(
                value.as_CFTypeRef(),
                K_AX_VALUE_TYPE_CF_RANGE,
                (&raw mut range).cast(),
            )
        };
        decoded != 0 && range.location >= 0 && range.length == 0
    }

    /// 仅在原应用仍持有焦点时复制一次，并保留原剪贴板中的所有项目。
    fn current_clipboard_selection(
        application: &NSRunningApplication,
        app_bundle_id: Option<String>,
    ) -> Result<Option<SelectionEvent>> {
        wait_for_hotkey_modifiers_to_release();
        // 探测选区和等待修饰键期间可能切换应用，复制应发给原应用。
        if !application.isActive() {
            return Ok(None);
        }
        let copied_text = copy_preserving_clipboard(
            &NSPasteboard::generalPasteboard(),
            || application.isActive(),
            copy_frontmost_selection,
        )?;
        let event = copied_text.and_then(|text| selection_event_from_text(text, app_bundle_id));
        if event
            .as_ref()
            .is_some_and(|event| looks_like_garbled_selection(&event.text))
        {
            tracing::warn!("macOS clipboard selected text still looked garbled");
            return Ok(None);
        }
        Ok(event)
    }

    /// 已绑定到剪贴板的项目不能再次写回，逐项复制每种格式到新的独立对象。
    fn snapshot_clipboard(
        pasteboard: &NSPasteboard,
    ) -> Result<Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>> {
        let unavailable = || Error::Selection("无法完整备份剪贴板，已跳过复制划词".to_owned());
        let items = pasteboard.pasteboardItems().ok_or_else(unavailable)?;
        let mut copies = Vec::with_capacity(items.len());
        for item in items.iter() {
            let copy = NSPasteboardItem::new();
            let types = item.types();
            if types.is_empty() {
                return Err(unavailable());
            }
            for format in types.iter() {
                let data = item.dataForType(&format).ok_or_else(unavailable)?;
                if !copy.setData_forType(&data, &format) {
                    return Err(unavailable());
                }
            }
            copies.push(ProtocolObject::from_retained(copy));
        }
        Ok(NSArray::from_retained_slice(&copies))
    }

    /// 通过所有权变化识别同文复制，超时或复制失败时无需清空剪贴板。
    fn copy_preserving_clipboard(
        pasteboard: &NSPasteboard,
        is_active: impl Fn() -> bool,
        copy: impl FnOnce() -> Result<()>,
    ) -> Result<Option<String>> {
        let before = pasteboard.changeCount();
        let previous = snapshot_clipboard(pasteboard)?;
        if !is_active() || pasteboard.changeCount() != before {
            return Ok(None);
        }
        copy()?;

        // 应用可以先清空再异步提供数据，等待文本就绪或本次复制超时。
        let copied = before.wrapping_add(1);
        let mut text = None;
        for _ in 0..CLIPBOARD_COPY_POLL_COUNT {
            thread::sleep(Duration::from_millis(CLIPBOARD_COPY_POLL_MS));
            let count = pasteboard.changeCount();
            if count == before {
                continue;
            }
            if count != copied || !is_active() {
                return Ok(None);
            }
            text = pasteboard.stringForType(unsafe { NSPasteboardTypeString });
            if text.is_some() {
                break;
            }
        }
        // 读取期间若发生另一次复制，保留新内容，避免误译或覆盖它。
        if !is_active() || pasteboard.changeCount() != copied {
            return Ok(None);
        }
        pasteboard.clearContents();
        if !previous.is_empty() && !pasteboard.writeObjects(&previous) {
            return Err(Error::Selection("划词后无法恢复剪贴板内容".to_owned()));
        }
        Ok(text.map(|value| value.to_string()))
    }

    /// 向前台应用发送只带 Command 修饰键的复制事件。
    fn copy_frontmost_selection() -> Result<()> {
        // Send Cmd+C from the SnapText process instead of delegating through
        // osascript; macOS blocks System Events key injection separately.
        let source = unsafe { CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE) };
        if source.is_null() {
            return Err(Error::Selection(
                "failed to create macOS keyboard event source".to_owned(),
            ));
        }

        let key_down = unsafe { CGEventCreateKeyboardEvent(source, KEY_CODE_C, true) };
        let key_up = unsafe { CGEventCreateKeyboardEvent(source, KEY_CODE_C, false) };

        if key_down.is_null() || key_up.is_null() {
            release_cf_object(key_down);
            release_cf_object(key_up);
            release_cf_object(source);
            return Err(Error::Selection(
                "failed to create macOS copy keyboard event".to_owned(),
            ));
        }

        unsafe {
            CGEventSetFlags(key_down, K_CG_EVENT_FLAG_MASK_COMMAND);
            CGEventSetFlags(key_up, K_CG_EVENT_FLAG_MASK_COMMAND);
            CGEventPost(K_CG_HID_EVENT_TAP, key_down);
            CGEventPost(K_CG_HID_EVENT_TAP, key_up);
        }

        release_cf_object(key_down);
        release_cf_object(key_up);
        release_cf_object(source);
        Ok(())
    }

    /// 等待热键修饰键释放，给 Option 死键组合留出一次短暂的稳定时间。
    fn wait_for_hotkey_modifiers_to_release() {
        for attempt in 0..HOTKEY_MODIFIER_RELEASE_ATTEMPTS {
            let flags =
                unsafe { CGEventSourceFlagsState(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE) };
            if flags & ACTIVE_HOTKEY_MODIFIER_MASK == 0 {
                if attempt > 0 {
                    thread::sleep(Duration::from_millis(HOTKEY_MODIFIER_RELEASE_SETTLE_MS));
                }
                return;
            }
            thread::sleep(Duration::from_millis(HOTKEY_MODIFIER_RELEASE_SETTLE_MS));
        }

        // Continue after a short wait so holding a modifier key does not hang
        // selection translation. The synthetic copy event still sets only Cmd.
        tracing::debug!("copying selection while a keyboard modifier is still pressed");
    }

    /// 在指定对象上限时查询属性，接管系统返回的 Core Foundation 对象。
    fn copy_attribute_value(element: AXUIElementRef, attribute: &str) -> Result<Option<CFType>> {
        let status =
            unsafe { AXUIElementSetMessagingTimeout(element, AX_MESSAGING_TIMEOUT_SECONDS) };
        if status == K_AX_ERROR_API_DISABLED {
            return Err(Error::Selection(
                ACCESSIBILITY_PERMISSION_REQUIRED.to_owned(),
            ));
        }
        if status != K_AX_ERROR_SUCCESS {
            return Err(Error::Selection(format!(
                "failed to set macOS Accessibility timeout with AXError {status}"
            )));
        }
        let attribute = CFString::new(attribute);
        let mut value: CFTypeRef = ptr::null_mut();
        let status = unsafe {
            AXUIElementCopyAttributeValue(element, attribute.as_concrete_TypeRef(), &mut value)
        };

        match status {
            K_AX_ERROR_SUCCESS => {
                if value.is_null() {
                    return Ok(None);
                }

                Ok(Some(unsafe { CFType::wrap_under_create_rule(value) }))
            }
            K_AX_ERROR_NO_VALUE | K_AX_ERROR_ATTRIBUTE_UNSUPPORTED => Ok(None),
            K_AX_ERROR_API_DISABLED => Err(Error::Selection(
                ACCESSIBILITY_PERMISSION_REQUIRED.to_owned(),
            )),
            _ => Err(Error::Selection(format!(
                "macOS Accessibility query failed with AXError {status}"
            ))),
        }
    }

    fn release_cf_object(object: *const core::ffi::c_void) {
        if !object.is_null() {
            unsafe { CFRelease(object) };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        unsafe extern "C" {
            /// 将测试用的范围包装成系统辅助功能属性值。
            fn AXValueCreate(value_type: u32, value: *const core::ffi::c_void) -> CFTypeRef;
        }

        /// 只检查系统提供的选项键和参数，测试过程不触发系统授权弹窗。
        #[test]
        fn selection_permission_targets_the_source_app_when_supported() {
            let target_key = accessibility_target_key();
            if objc2::available!(macos = 27.3) {
                assert!(target_key.is_some());
            }
            let key = target_key.unwrap_or_else(|| CFString::new("test-target"));
            let source = "com.example.editor";
            let prompt_key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
            for prompt in [false, true] {
                let options = accessibility_options(Some(key.clone()), Some(source), prompt);
                assert_eq!(*options.get(&key), CFString::new(source).as_CFType());
                assert_eq!(
                    *options.get(&prompt_key),
                    CFBoolean::from(prompt).as_CFType()
                );
            }
            let missing = accessibility_options(Some(key), None, true);
            assert_eq!(
                *missing.get(&prompt_key),
                CFBoolean::false_value().as_CFType()
            );
            let legacy = accessibility_options(None, Some(source), true);
            assert_eq!(legacy.len(), 1);
            assert_eq!(*legacy.get(prompt_key), CFBoolean::true_value().as_CFType());
        }

        /// 目标应用拒绝读取后须直接报告权限错误，避免继续向它发送复制快捷键。
        #[test]
        fn denied_access_skips_clipboard_probe() {
            let denied = Error::Selection(ACCESSIBILITY_PERMISSION_REQUIRED.to_owned());
            let result = selection_with_clipboard_fallback(Err(denied), || {
                panic!("denied access must not probe the clipboard");
            });
            assert!(
                matches!(result, Err(Error::Selection(reason)) if reason == ACCESSIBILITY_PERMISSION_REQUIRED)
            );
        }

        /// 已确认空选区时应立即返回，避免触发剪贴板等待。
        #[test]
        fn confirmed_empty_selection_skips_clipboard_probe() {
            let selection =
                selection_with_clipboard_fallback(Ok(AccessibilitySelection::Empty), || {
                    panic!("empty selection must not probe the clipboard");
                });

            assert_eq!(selection.expect("selection result"), None);
        }

        /// 辅助功能信息不可用时仍能复制选中的文本。
        #[test]
        fn unavailable_accessibility_selection_uses_clipboard() {
            let copied = selection_event_from_text("选中的文本", None);
            let selection =
                selection_with_clipboard_fallback(Ok(AccessibilitySelection::Unavailable), || {
                    Ok(copied.clone())
                });

            assert_eq!(selection.expect("selection result"), copied);
        }

        /// 有效的原生选区应直接返回，避免触碰用户剪贴板。
        #[test]
        fn accessibility_text_skips_clipboard_probe() {
            let native = selection_event_from_text("native text", None).expect("native selection");
            let selection = selection_with_clipboard_fallback(
                Ok(AccessibilitySelection::Text(native.clone())),
                || panic!("valid selection must not probe the clipboard"),
            );
            assert_eq!(selection.expect("accessibility result"), Some(native));
        }

        /// 仅操作新建的命名剪贴板，测试结束时释放系统持有的临时数据。
        fn with_test_pasteboard(test: impl FnOnce(&NSPasteboard)) {
            let board = NSPasteboard::pasteboardWithUniqueName();
            test(&board);
            // SAFETY: releaseGlobally 是 NSPasteboard 提供的无参清理方法，仅用于临时板。
            let _: () = unsafe { objc2::msg_send![&*board, releaseGlobally] };
        }

        /// 以一次所有权变化模拟前台应用响应复制快捷键。
        fn put_test_text(board: &NSPasteboard, text: &str) {
            board.clearContents();
            let text_type = unsafe { NSPasteboardTypeString };
            assert!(
                board.setString_forType(&objc2_foundation::NSString::from_str(text), text_type)
            );
        }

        /// 多项目、多格式和重复文本均须原样保留，文件 URL 不能降级成路径文字。
        #[test]
        fn clipboard_copy_restores_all_items_and_formats() {
            use objc2_app_kit::{
                NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeRTF,
            };
            use objc2_foundation::{NSData, NSString};

            with_test_pasteboard(|board| {
                let rich = NSPasteboardItem::new();
                let image = NSPasteboardItem::new();
                let file = NSPasteboardItem::new();
                let text_type = unsafe { NSPasteboardTypeString };
                let utf16_type = NSString::from_str("public.utf16-external-plain-text");
                let rtf_type = unsafe { NSPasteboardTypeRTF };
                let png_type = unsafe { NSPasteboardTypePNG };
                let file_type = unsafe { NSPasteboardTypeFileURL };
                let rtf = NSData::with_bytes(br"{\rtf1 original}");
                let utf16 = NSData::with_bytes(b"\xff\xfeo\0r\0i\0g\0i\0n\0a\0l\0");
                let png = NSData::with_bytes(b"\x89PNG\r\n\x1a\n");
                let url = NSData::with_bytes(b"file:///tmp/snaptext-fixture.png");
                assert!(rich.setData_forType(&NSData::with_bytes(b"original"), text_type));
                assert!(rich.setData_forType(&rtf, rtf_type));
                // AppKit 会为 RTF 延迟生成 UTF-16。显式填入该格式，避免测试线程回调自己。
                assert!(rich.setData_forType(&utf16, &utf16_type));
                assert!(image.setData_forType(&png, png_type));
                assert!(file.setData_forType(&url, file_type));
                board.clearContents();
                assert!(board.writeObjects(&NSArray::from_slice(&[
                    ProtocolObject::from_ref(&*rich),
                    ProtocolObject::from_ref(&*image),
                    ProtocolObject::from_ref(&*file),
                ])));

                for text in ["original", "new selection"] {
                    let selected = copy_preserving_clipboard(
                        board,
                        || true,
                        || {
                            put_test_text(board, text);
                            Ok(())
                        },
                    )
                    .expect("copy");
                    assert_eq!(selected.as_deref(), Some(text));
                    let items = board.pasteboardItems().expect("restored items");
                    assert_eq!(items.len(), 3);
                    let restored = items.objectAtIndex(0);
                    assert_eq!(
                        restored.stringForType(text_type).unwrap().to_string(),
                        "original"
                    );
                    assert_eq!(restored.dataForType(rtf_type).as_deref(), Some(&*rtf));
                    assert_eq!(restored.dataForType(&utf16_type).as_deref(), Some(&*utf16));
                    assert_eq!(
                        items.objectAtIndex(1).dataForType(png_type).as_deref(),
                        Some(&*png)
                    );
                    assert_eq!(
                        items.objectAtIndex(2).dataForType(file_type).as_deref(),
                        Some(&*url)
                    );
                }
            });
        }

        /// 空剪贴板仍为空，复制失败和用户随后复制的新内容均应保留现场。
        #[test]
        fn clipboard_copy_preserves_empty_and_concurrently_replaced_contents() {
            with_test_pasteboard(|board| {
                let copied = copy_preserving_clipboard(
                    board,
                    || true,
                    || {
                        put_test_text(board, "temporary");
                        Ok(())
                    },
                )
                .expect("empty clipboard");
                assert_eq!(copied.as_deref(), Some("temporary"));
                assert!(board.pasteboardItems().unwrap().is_empty());

                put_test_text(board, "original");
                let count = board.changeCount();
                let failed = copy_preserving_clipboard(
                    board,
                    || true,
                    || Err(Error::Selection("copy failed".into())),
                );
                assert!(failed.is_err());
                assert_eq!(board.changeCount(), count);
                let interrupted = copy_preserving_clipboard(
                    board,
                    || true,
                    || {
                        put_test_text(board, "temporary");
                        put_test_text(board, "newer copy");
                        Ok(())
                    },
                )
                .expect("another copy");
                assert!(interrupted.is_none());
                let latest = board
                    .stringForType(unsafe { NSPasteboardTypeString })
                    .unwrap();
                assert_eq!(latest.to_string(), "newer copy");
            });
        }

        /// 失焦时跳过复制，应用未响应时也不能把之前的剪贴板内容当作选区。
        #[test]
        fn clipboard_probe_skips_inactive_and_unresponsive_apps() {
            with_test_pasteboard(|board| {
                put_test_text(board, "original");
                let before = board.changeCount();
                let inactive = copy_preserving_clipboard(
                    board,
                    || false,
                    || panic!("do not send copy after losing focus"),
                )
                .expect("inactive app");
                assert!(inactive.is_none());
                let timeout =
                    copy_preserving_clipboard(board, || true, || Ok(())).expect("unresponsive app");
                assert!(timeout.is_none());
                assert_eq!(board.changeCount(), before);
            });
        }

        /// 只有有效的零长度范围能确认选区为空。
        #[test]
        fn collapsed_selection_range_requires_a_valid_caret() {
            for (location, length, expected) in [(0, 0, true), (2, 4, false), (-1, 0, false)] {
                let range = CFRange { location, length };
                let value =
                    unsafe { AXValueCreate(K_AX_VALUE_TYPE_CF_RANGE, (&raw const range).cast()) };
                assert!(!value.is_null());
                let value = unsafe { CFType::wrap_under_create_rule(value) };
                assert_eq!(is_collapsed_selection_range(&value), expected);
            }
            assert!(!is_collapsed_selection_range(
                &CFString::new("").as_CFType()
            ));
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        io,
        process::{Command, Output},
    };

    use super::{SelectionEvent, selection_event_from_text};
    use crate::{Error, Result};

    #[derive(Debug, Clone, Copy)]
    struct SelectionCommand {
        program: &'static str,
        args: &'static [&'static str],
    }

    const SELECTION_COMMANDS: &[SelectionCommand] = &[
        // Wayland compositors commonly expose the primary selection through wl-clipboard.
        SelectionCommand {
            program: "wl-paste",
            args: &["--primary", "--no-newline"],
        },
        SelectionCommand {
            program: "wl-paste",
            args: &["--no-newline"],
        },
        // X11 keeps selected text in PRIMARY; CLIPBOARD is a useful fallback.
        SelectionCommand {
            program: "xclip",
            args: &["-selection", "primary", "-out"],
        },
        SelectionCommand {
            program: "xclip",
            args: &["-selection", "clipboard", "-out"],
        },
        SelectionCommand {
            program: "xsel",
            args: &["--primary", "--output"],
        },
        SelectionCommand {
            program: "xsel",
            args: &["--clipboard", "--output"],
        },
    ];

    pub fn current_selection() -> Result<Option<SelectionEvent>> {
        for command in SELECTION_COMMANDS {
            match run_selection_command(*command)? {
                Some(text) => {
                    if let Some(event) = selection_event_from_text(text, None) {
                        return Ok(Some(event));
                    }
                }
                None => continue,
            }
        }

        Ok(None)
    }

    fn run_selection_command(command: SelectionCommand) -> Result<Option<String>> {
        let output = match Command::new(command.program).args(command.args).output() {
            Ok(output) => output,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(Error::Selection(format!(
                    "failed to run {}: {err}",
                    command.program
                )));
            }
        };

        parse_selection_command_output(command.program, output)
    }

    fn parse_selection_command_output(program: &str, output: Output) -> Result<Option<String>> {
        if output.status.success() {
            return Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
        }

        if output.status.code() == Some(1) && output.stdout.is_empty() {
            return Ok(None);
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.is_empty() {
            return Ok(None);
        }

        Err(Error::Selection(format!(
            "{program} failed while reading Linux selection: {stderr}"
        )))
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::{
        io,
        process::{Child, Command, Output, Stdio},
        ptr, thread,
        time::{Duration, Instant},
    };

    use super::{
        SelectionEvent, WindowsClipboardProbeStrategy, selection_event_from_text,
        windows_clipboard_probe_strategy,
    };
    use crate::{Error, Result};
    use windows::Win32::{
        Foundation::{
            ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, SetLastError,
        },
        Globalization::{CP_ACP, MultiByteToWideChar},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
                GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
                SetClipboardData,
            },
            Memory::{GHND, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
                SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
                VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
            },
            WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow},
        },
    };

    const CLIPBOARD_COPY_ATTEMPTS: usize = 6;
    const CLIPBOARD_COPY_SETTLE_MS: u64 = 70;
    const CLIPBOARD_COPY_ROUNDS: usize = 2;
    const HOTKEY_MODIFIER_RELEASE_ATTEMPTS: usize = 20;
    const HOTKEY_MODIFIER_RELEASE_SETTLE_MS: u64 = 25;
    const CLIPBOARD_OPEN_ATTEMPTS: usize = 8;
    const CLIPBOARD_OPEN_RETRY_MS: u64 = 25;
    const CLIPBOARD_ANSI_TEXT_FORMAT: u32 = 1;
    const CLIPBOARD_UNICODE_TEXT_FORMAT: u32 = CF_UNICODETEXT.0 as u32;
    const KEY_CODE_C: u16 = b'C' as u16;
    const UIA_TIMEOUT_MS: u64 = 800;
    const UIA_POLL_MS: u64 = 20;

    const UIA_SELECTION_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$focused = [System.Windows.Automation.AutomationElement]::FocusedElement
if ($null -eq $focused) { exit 1 }
$pattern = $null
if (-not $focused.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) { exit 1 }
$ranges = $pattern.GetSelection()
if ($null -eq $ranges -or $ranges.Count -eq 0) { exit 1 }
$texts = New-Object System.Collections.Generic.List[string]
foreach ($range in $ranges) {
    $text = $range.GetText(-1)
    if (-not [string]::IsNullOrWhiteSpace($text)) {
        $texts.Add($text)
    }
}
if ($texts.Count -eq 0) { exit 1 }
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::Write(($texts -join "`n"))
"#;

    /// Reads the foreground selection through UI Automation, then falls back to Ctrl+C.
    pub fn current_selection() -> Result<Option<SelectionEvent>> {
        let foreground_window = unsafe { GetForegroundWindow() };
        // The global-hotkey crate reports Released after the main key is up, while Alt/Ctrl
        // can still be physically held. Wait before starting either Windows selection path.
        wait_for_hotkey_modifiers_to_release();
        match current_uia_selection() {
            Ok(Some(event)) => return Ok(Some(event)),
            Ok(None) => {}
            Err(err) => {
                // UI Automation is only a fast path. Restricted PowerShell policies and
                // applications without a TextPattern must still reach the Ctrl+C fallback.
                tracing::debug!(error = %err, "Windows UI Automation selection read failed; trying clipboard fallback");
            }
        }

        current_clipboard_selection(foreground_window)
    }

    /// Reads the focused text selection through the PowerShell UI Automation bridge.
    fn current_uia_selection() -> Result<Option<SelectionEvent>> {
        let output = match run_uia_powershell() {
            Ok(output) => output,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(Error::Selection(format!(
                    "failed to run powershell UI Automation selection reader: {err}"
                )));
            }
        };

        parse_powershell_selection_output(output)
    }

    /// Runs the UI Automation PowerShell probe with a bounded lifetime.
    fn run_uia_powershell() -> io::Result<Output> {
        let child = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                UIA_SELECTION_SCRIPT,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        wait_for_process_output(child, Duration::from_millis(UIA_TIMEOUT_MS))
    }

    /// Waits for a child process without allowing a stuck UIA provider to block hotkeys.
    fn wait_for_process_output(mut child: Child, timeout: Duration) -> io::Result<Output> {
        let deadline = Instant::now() + timeout;
        loop {
            if child.try_wait()?.is_some() {
                return child.wait_with_output();
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "PowerShell UI Automation probe timed out",
                ));
            }
            thread::sleep(Duration::from_millis(UIA_POLL_MS));
        }
    }

    fn parse_powershell_selection_output(output: Output) -> Result<Option<SelectionEvent>> {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            return Ok(selection_event_from_text(text, None));
        }

        if output.status.code() == Some(1) {
            return Ok(None);
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.is_empty() {
            return Ok(None);
        }

        Err(Error::Selection(format!(
            "PowerShell UI Automation selection reader failed: {stderr}"
        )))
    }

    /// Uses a reversible marker for plain text, or sequence tracking for rich clipboard data.
    fn current_clipboard_selection(foreground_window: HWND) -> Result<Option<SelectionEvent>> {
        let previous_clipboard = match snapshot_clipboard()? {
            ClipboardSnapshot::Opaque { sequence_number } => {
                // Rich and custom formats cannot be reconstructed safely. Avoid writing a
                // marker first; if there is no selection, the clipboard sequence stays intact.
                let selected_text =
                    copy_selection_after_sequence(foreground_window, sequence_number)?;
                return Ok(selected_text.and_then(|text| selection_event_from_text(text, None)));
            }
            restorable => restorable,
        };

        let marker = format!("snaptext-selection-marker-{}", uuid::Uuid::new_v4());
        let _restore = ClipboardRestoreGuard::new(previous_clipboard);

        write_clipboard_text(&marker)?;
        if !copy_frontmost_selection_to_clipboard(foreground_window, &marker)? {
            return Ok(None);
        }

        let selected_text = read_clipboard_text()?;
        Ok(selection_event_from_text(selected_text, None))
    }

    /// Captures restorable text state or records the sequence of an opaque clipboard state.
    fn snapshot_clipboard() -> Result<ClipboardSnapshot> {
        let sequence_number = unsafe { GetClipboardSequenceNumber() };
        let _clipboard = ClipboardGuard::open()?;
        let mut format = 0;
        let mut formats = Vec::new();
        loop {
            unsafe {
                SetLastError(ERROR_SUCCESS);
            }
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                let error = unsafe { GetLastError() };
                if error != ERROR_SUCCESS {
                    return Err(Error::Selection(format!(
                        "failed to enumerate clipboard formats: Windows error {}",
                        error.0
                    )));
                }
                break;
            }
            formats.push(format);
        }

        match windows_clipboard_probe_strategy(&formats) {
            WindowsClipboardProbeStrategy::RestoreEmpty => Ok(ClipboardSnapshot::Empty),
            WindowsClipboardProbeStrategy::RestorePlainText => {
                read_clipboard_text_locked().map(ClipboardSnapshot::Text)
            }
            WindowsClipboardProbeStrategy::ObserveSequence => {
                Ok(ClipboardSnapshot::Opaque { sequence_number })
            }
        }
    }

    /// Copies a selection without first replacing rich clipboard data with a marker.
    fn copy_selection_after_sequence(
        foreground_window: HWND,
        previous_sequence: u32,
    ) -> Result<Option<String>> {
        let mut last_read_error = None;
        for round in 0..CLIPBOARD_COPY_ROUNDS {
            copy_frontmost_selection(foreground_window)?;
            for _ in 0..CLIPBOARD_COPY_ATTEMPTS {
                thread::sleep(Duration::from_millis(CLIPBOARD_COPY_SETTLE_MS));
                if unsafe { GetClipboardSequenceNumber() } == previous_sequence {
                    continue;
                }
                match read_clipboard_text() {
                    Ok(text) if !text.is_empty() => return Ok(Some(text)),
                    Ok(_) => last_read_error = None,
                    Err(err) => last_read_error = Some(err),
                }
            }

            if round + 1 < CLIPBOARD_COPY_ROUNDS {
                thread::sleep(Duration::from_millis(CLIPBOARD_COPY_SETTLE_MS));
            }
        }

        if unsafe { GetClipboardSequenceNumber() } != previous_sequence
            && let Some(err) = last_read_error
        {
            return Err(err);
        }
        Ok(None)
    }

    fn copy_frontmost_selection_to_clipboard(
        foreground_window: HWND,
        marker: &str,
    ) -> Result<bool> {
        for round in 0..CLIPBOARD_COPY_ROUNDS {
            copy_frontmost_selection(foreground_window)?;
            if wait_for_copied_selection(marker)? {
                return Ok(true);
            }

            if round + 1 < CLIPBOARD_COPY_ROUNDS {
                thread::sleep(Duration::from_millis(CLIPBOARD_COPY_SETTLE_MS));
            }
        }

        Ok(false)
    }

    fn wait_for_copied_selection(marker: &str) -> Result<bool> {
        for _ in 0..CLIPBOARD_COPY_ATTEMPTS {
            thread::sleep(Duration::from_millis(CLIPBOARD_COPY_SETTLE_MS));
            let text = read_clipboard_text()?;
            if !text.is_empty() && text != marker {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn copy_frontmost_selection(foreground_window: HWND) -> Result<()> {
        wait_for_hotkey_modifiers_to_release();
        if !foreground_window.is_invalid() {
            unsafe {
                // 全局快捷键回调可能短暂改变前台窗口，复制前把焦点还给原应用。
                let _ = SetForegroundWindow(foreground_window);
            }
            thread::sleep(Duration::from_millis(CLIPBOARD_COPY_SETTLE_MS));
        }

        let inputs = [
            keyboard_input(VK_CONTROL.0, false),
            keyboard_input(KEY_CODE_C, false),
            keyboard_input(KEY_CODE_C, true),
            keyboard_input(VK_CONTROL.0, true),
        ];
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent != inputs.len() as u32 {
            return Err(Error::Selection(
                "failed to send Windows copy keyboard event".to_owned(),
            ));
        }
        Ok(())
    }

    fn keyboard_input(key_code: u16, key_up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key_code),
                    wScan: 0,
                    dwFlags: if key_up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn wait_for_hotkey_modifiers_to_release() {
        for _ in 0..HOTKEY_MODIFIER_RELEASE_ATTEMPTS {
            if !modifier_key_is_pressed(VK_LCONTROL)
                && !modifier_key_is_pressed(VK_RCONTROL)
                && !modifier_key_is_pressed(VK_LMENU)
                && !modifier_key_is_pressed(VK_RMENU)
                && !modifier_key_is_pressed(VK_LSHIFT)
                && !modifier_key_is_pressed(VK_RSHIFT)
                && !modifier_key_is_pressed(VK_LWIN)
                && !modifier_key_is_pressed(VK_RWIN)
            {
                return;
            }
            thread::sleep(Duration::from_millis(HOTKEY_MODIFIER_RELEASE_SETTLE_MS));
        }

        tracing::debug!("copying selection while a Windows keyboard modifier is still pressed");
    }

    fn modifier_key_is_pressed(key: VIRTUAL_KEY) -> bool {
        unsafe { GetAsyncKeyState(key.0 as i32) & 0x8000_u16 as i16 != 0 }
    }

    fn read_clipboard_text() -> Result<String> {
        let _clipboard = ClipboardGuard::open()?;
        read_clipboard_text_locked()
    }

    /// Reads text clipboard data while the caller owns the open clipboard handle.
    fn read_clipboard_text_locked() -> Result<String> {
        if unsafe { IsClipboardFormatAvailable(CLIPBOARD_UNICODE_TEXT_FORMAT) }.is_ok()
            && let Some(text) = read_clipboard_unicode_text_locked()?
        {
            return Ok(text);
        }

        if unsafe { IsClipboardFormatAvailable(CLIPBOARD_ANSI_TEXT_FORMAT) }.is_err() {
            return Ok(String::new());
        }

        read_clipboard_ansi_text_locked()
    }

    /// Reads Unicode clipboard data while the caller owns the open clipboard handle.
    fn read_clipboard_unicode_text_locked() -> Result<Option<String>> {
        let handle = unsafe { GetClipboardData(CLIPBOARD_UNICODE_TEXT_FORMAT) }
            .map_err(|err| Error::Selection(format!("failed to read clipboard text: {err}")))?;
        if handle.is_invalid() {
            return Ok(None);
        }

        let clipboard_memory = HGLOBAL(handle.0);
        let ptr = unsafe { GlobalLock(clipboard_memory) } as *const u16;
        if ptr.is_null() {
            return Ok(None);
        }

        let max_units = unsafe { GlobalSize(clipboard_memory) } / std::mem::size_of::<u16>();
        let text = read_wide_null_terminated(ptr, max_units);
        unsafe {
            let _ = GlobalUnlock(clipboard_memory);
        }
        Ok(Some(text))
    }

    /// Reads legacy ANSI clipboard data using the current Windows code page.
    fn read_clipboard_ansi_text_locked() -> Result<String> {
        let handle = unsafe { GetClipboardData(CLIPBOARD_ANSI_TEXT_FORMAT) }.map_err(|err| {
            Error::Selection(format!("failed to read ANSI clipboard text: {err}"))
        })?;
        if handle.is_invalid() {
            return Ok(String::new());
        }

        let clipboard_memory = HGLOBAL(handle.0);
        let ptr = unsafe { GlobalLock(clipboard_memory) } as *const u8;
        if ptr.is_null() {
            return Ok(String::new());
        }
        let max_bytes = unsafe { GlobalSize(clipboard_memory) };
        let values = unsafe { std::slice::from_raw_parts(ptr, max_bytes) };
        let len = values
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(values.len());
        let text = ansi_bytes_to_string(&values[..len]);
        unsafe {
            let _ = GlobalUnlock(clipboard_memory);
        }
        text
    }

    /// Converts bytes from CF_TEXT using the active Windows ANSI code page.
    fn ansi_bytes_to_string(bytes: &[u8]) -> Result<String> {
        if bytes.is_empty() {
            return Ok(String::new());
        }
        let required = unsafe { MultiByteToWideChar(CP_ACP, Default::default(), bytes, None) };
        if required <= 0 {
            return Err(Error::Selection(
                "failed to decode ANSI clipboard text".to_owned(),
            ));
        }
        let mut wide = vec![0_u16; required as usize];
        let written =
            unsafe { MultiByteToWideChar(CP_ACP, Default::default(), bytes, Some(&mut wide)) };
        if written <= 0 {
            return Err(Error::Selection(
                "failed to decode ANSI clipboard text".to_owned(),
            ));
        }
        wide.truncate(written as usize);
        Ok(String::from_utf16_lossy(&wide))
    }

    fn write_clipboard_text(text: &str) -> Result<()> {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        let handle = unsafe { GlobalAlloc(GHND, byte_len) }
            .map_err(|err| Error::Selection(format!("failed to allocate clipboard text: {err}")))?;
        let ptr = unsafe { GlobalLock(handle) } as *mut u16;
        if ptr.is_null() {
            unsafe {
                let _ = GlobalFree(Some(handle));
            }
            return Err(Error::Selection(
                "failed to lock clipboard text allocation".to_owned(),
            ));
        }

        unsafe {
            ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(handle);
        }

        let clipboard = match ClipboardGuard::open() {
            Ok(clipboard) => clipboard,
            Err(err) => {
                unsafe {
                    let _ = GlobalFree(Some(handle));
                }
                return Err(err);
            }
        };
        if let Err(err) = unsafe { EmptyClipboard() } {
            drop(clipboard);
            unsafe {
                let _ = GlobalFree(Some(handle));
            }
            return Err(Error::Selection(format!(
                "failed to clear clipboard: {err}"
            )));
        }

        let set_result =
            unsafe { SetClipboardData(CLIPBOARD_UNICODE_TEXT_FORMAT, Some(HANDLE(handle.0))) };
        if set_result.is_err() {
            drop(clipboard);
            unsafe {
                let _ = GlobalFree(Some(handle));
            }
            return Err(Error::Selection(
                "failed to write clipboard text".to_owned(),
            ));
        }
        Ok(())
    }

    #[derive(Debug)]
    enum ClipboardSnapshot {
        Text(String),
        Empty,
        Opaque {
            /// Clipboard sequence observed before sending the synthetic Ctrl+C.
            sequence_number: u32,
        },
    }

    struct ClipboardRestoreGuard {
        /// Clipboard state captured before the Ctrl+C fallback wrote its marker.
        snapshot: ClipboardSnapshot,
    }

    impl ClipboardRestoreGuard {
        /// Arms a guard that restores the original clipboard state on scope exit.
        fn new(snapshot: ClipboardSnapshot) -> Self {
            Self { snapshot }
        }
    }

    impl Drop for ClipboardRestoreGuard {
        fn drop(&mut self) {
            let result = match &self.snapshot {
                ClipboardSnapshot::Text(text) => write_clipboard_text(text),
                ClipboardSnapshot::Empty => clear_clipboard(),
                ClipboardSnapshot::Opaque { .. } => Ok(()),
            };
            if let Err(err) = result {
                tracing::warn!(error = %err, "failed to restore clipboard after Windows selection fallback");
            }
        }
    }

    /// Clears an empty clipboard snapshot without leaving the temporary marker behind.
    fn clear_clipboard() -> Result<()> {
        let _clipboard = ClipboardGuard::open()?;
        unsafe {
            EmptyClipboard()
                .map_err(|err| Error::Selection(format!("failed to clear clipboard: {err}")))?;
        }
        Ok(())
    }

    /// Reads at most the allocated number of UTF-16 units from clipboard memory.
    fn read_wide_null_terminated(ptr: *const u16, max_units: usize) -> String {
        let values = unsafe { std::slice::from_raw_parts(ptr, max_units) };
        let len = values
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(values.len());
        String::from_utf16_lossy(&values[..len])
    }

    struct ClipboardGuard;

    impl ClipboardGuard {
        /// Opens the Windows clipboard, retrying while another process temporarily owns it.
        fn open() -> Result<Self> {
            let mut last_error = None;
            for attempt in 0..CLIPBOARD_OPEN_ATTEMPTS {
                match unsafe { OpenClipboard(None) } {
                    Ok(()) => return Ok(Self),
                    Err(err) => {
                        last_error = Some(err);
                        if attempt + 1 < CLIPBOARD_OPEN_ATTEMPTS {
                            thread::sleep(Duration::from_millis(CLIPBOARD_OPEN_RETRY_MS));
                        }
                    }
                }
            }
            Err(Error::Selection(format!(
                "failed to open clipboard after retries: {}",
                last_error
                    .map(|err| err.to_string())
                    .unwrap_or_else(|| "unknown Windows error".to_owned())
            )))
        }
    }

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_event_keeps_text_payload() {
        let event = SelectionEvent {
            text: "hello".to_owned(),
            app_bundle_id: Some("com.example.app".to_owned()),
        };

        assert_eq!(event.text, "hello");
        assert_eq!(event.app_bundle_id.as_deref(), Some("com.example.app"));
    }

    /// Confirms that rich clipboard formats use sequence observation instead of marker replacement.
    #[test]
    fn windows_clipboard_probe_strategy_preserves_rich_data_until_copy() {
        assert!(is_restorable_windows_clipboard_format(WINDOWS_CF_TEXT));
        assert!(is_restorable_windows_clipboard_format(
            WINDOWS_CF_UNICODETEXT
        ));
        assert!(is_restorable_windows_clipboard_format(WINDOWS_CF_LOCALE));
        assert!(!is_restorable_windows_clipboard_format(2)); // CF_BITMAP
        assert!(!is_restorable_windows_clipboard_format(13_337)); // Registered/custom format.
        assert_eq!(
            windows_clipboard_probe_strategy(&[]),
            WindowsClipboardProbeStrategy::RestoreEmpty
        );
        assert_eq!(
            windows_clipboard_probe_strategy(&[
                WINDOWS_CF_TEXT,
                WINDOWS_CF_UNICODETEXT,
                WINDOWS_CF_LOCALE,
            ]),
            WindowsClipboardProbeStrategy::RestorePlainText
        );
        assert_eq!(
            windows_clipboard_probe_strategy(&[WINDOWS_CF_UNICODETEXT, 13_337]),
            WindowsClipboardProbeStrategy::ObserveSequence
        );
        assert_eq!(
            windows_clipboard_probe_strategy(&[WINDOWS_CF_TEXT]),
            WindowsClipboardProbeStrategy::ObserveSequence
        );
    }

    #[test]
    fn normalizes_selection_text() {
        assert_eq!(
            normalize_selection_text("\n\t hello world \r\0"),
            "hello world"
        );
    }

    #[test]
    fn detects_placeholder_heavy_garbled_selection_text() {
        assert!(looks_like_garbled_selection(
            "??? API ???????????? AI ???????? OpenAI ?? � ???? base URL ?????"
        ));
        assert!(looks_like_garbled_selection(
            "??????????python3 scripts/package_desktop.py --no-sign ?? DMG\n???????????????????????? DMG ??"
        ));
        assert!(looks_like_garbled_selection(
            // Keep the mojibake sample escaped so the source has no invisible control chars.
            "\u{e5}\u{88}\u{92}\u{e8}\u{af}\u{8d}\u{e4}\u{b8}\u{ad}\u{e6}\u{96}\u{87}\u{e5}\u{b0}\u{b1}\u{e6}\u{9c}\u{89}\u{e9}\u{97}\u{ae}\u{e9}\u{a2}\u{98}"
        ));
        assert!(!looks_like_garbled_selection("OpenAI base URL 是什么？"));
        assert!(!looks_like_garbled_selection("what??? really?"));
        assert!(!looks_like_garbled_selection(
            "déjà vu café résumé — normal accents"
        ));
    }

    #[test]
    fn normalizes_multiline_selection_text() {
        assert_eq!(
            normalize_selection_text("\0 first line \r\n\tsecond line\t\r\n\r\n\r\n third line \0"),
            "first line\nsecond line\n\nthird line"
        );
    }

    #[test]
    fn empty_selection_text_returns_no_event() {
        assert_eq!(selection_event_from_text(" \n\t", None), None);
    }

    #[test]
    fn selection_event_normalizes_text_and_preserves_app_context() {
        let event = selection_event_from_text(
            "\0 hello \r\n\r\n world \t",
            Some("com.example.editor".to_owned()),
        )
        .expect("selection event");

        assert_eq!(event.text, "hello\n\nworld");
        assert_eq!(event.app_bundle_id.as_deref(), Some("com.example.editor"));
    }
}
