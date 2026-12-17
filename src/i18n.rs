//! Bilingual localization (Arabic RTL & English LTR), timestamps, and byte formatting.
//! Zero-tzdata-bloat: uses OS `localtime_r` directly via `libc`.

const AR_MONTHS: [&str; 12] = [
    "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
    "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
];
const EN_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const AR_DAYS: [&str; 7] = ["الأحد", "الإثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت"];
const EN_DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// Supported UI languages as `(code, native_label)` pairs.
/// Adding a new language here automatically populates the Settings dropdown menu.
pub const SUPPORTED_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ar", "العربية"),
];

pub fn language_label(code: &str) -> &'static str {
    SUPPORTED_LANGUAGES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, label)| *label)
        .unwrap_or("English")
}

pub fn tr(key: &str, lang: &str) -> &'static str {
    let ar = lang == "ar";
    match key {
        "app_name" => "ClipDeck",
        "app_tagline" => if ar { "مدير حافظة سريع وخاص" } else { "A fast, private clipboard manager" },
        "search_placeholder" => if ar { "ابحث في الحافظة" } else { "Search clipboard" },
        "filter_all" => if ar { "الكل" } else { "All" },
        "filter_pinned" => if ar { "المثبّتة" } else { "Pinned" },
        "filter_text" => if ar { "نصوص" } else { "Text" },
        "filter_images" => if ar { "صور" } else { "Images" },
        "section_pinned" => if ar { "المثبّتة" } else { "Pinned" },
        "section_today" => if ar { "اليوم" } else { "Today" },
        "section_yesterday" => if ar { "أمس" } else { "Yesterday" },
        "section_week" => if ar { "هذا الأسبوع" } else { "This week" },
        "section_older" => if ar { "أقدم" } else { "Older" },
        "kind_text" => if ar { "نص" } else { "Text" },
        "kind_link" => if ar { "رابط" } else { "Link" },
        "kind_code" => if ar { "كود" } else { "Code" },
        "kind_email" => if ar { "بريد" } else { "Email" },
        "kind_color" => if ar { "لون" } else { "Color" },
        "kind_image" => if ar { "صورة" } else { "Image" },
        "kind_short_link" => if ar { "رابط مختصر" } else { "short link" },
        "meta_tracking_removed" => if ar { "أُزيل التتبّع" } else { "Tracking removed" },
        "active_in_clipboard" => if ar { "في الحافظة" } else { "In clipboard" },
        "copied_label" => if ar { "تم النسخ" } else { "Copied" },
        "status_paused" => if ar { "التسجيل متوقف — لن يُحفظ ما تنسخه الآن." } else { "Recording is paused — new copies aren't saved." },
        "status_resume" => if ar { "استئناف" } else { "Resume" },
        "footer_keep_open" => if ar { "تبقى مفتوحة" } else { "Stays open" },
        "hint_paste" => if ar { "لصق" } else { "Paste" },
        "hint_copy" => if ar { "نسخ" } else { "Copy" },
        "hint_copy_only" => if ar { "نسخ فقط" } else { "Copy only" },
        "hint_quick" => if ar { "اختيار سريع" } else { "Quick pick" },
        "empty_title" => if ar { "لا شيء هنا بعد" } else { "Nothing here yet" },
        "empty_search_subtitle" => if ar { "جرّب كلمة أخرى أو غيّر الفلتر." } else { "Try a different word or switch the filter." },
        "empty_pinned_title" => if ar { "لا عناصر مثبّتة" } else { "No pinned items" },
        "empty_pinned_subtitle" => if ar { "ثبّت ما تستخدمه كثيراً ليبقى في الأعلى ولا يُحذف تلقائياً." } else { "Pin what you use often — it stays on top and is never pruned." },
        "toast_pinned" => if ar { "تم التثبيت" } else { "Pinned" },
        "toast_unpinned" => if ar { "أُلغي التثبيت" } else { "Unpinned" },
        "toast_deleted" => if ar { "حُذف العنصر" } else { "Item deleted" },
        "toast_undo" => if ar { "تراجع" } else { "Undo" },
        "toast_paused" => if ar { "التسجيل متوقف مؤقتاً" } else { "Recording paused" },
        "toast_resumed" => if ar { "استؤنف التسجيل" } else { "Recording resumed" },
        "toast_secret_skipped" => if ar { "لم يُحفظ: نُسخ من مدير كلمات المرور" } else { "Not saved: copied from a password manager" },
        "toast_original_copied" => if ar { "نُسخ الرابط الأصلي" } else { "Original link copied" },
        "toast_edited" => if ar { "حُفظ التعديل" } else { "Changes saved" },
        "toast_edit_empty" => if ar { "لا يمكن حفظ نص فارغ" } else { "Cannot save empty text" },
        "toast_edit_too_long" => if ar { "النص أطول من الحد المسموح" } else { "Text exceeds the maximum length" },
        "toast_cleared_all" => if ar { "مُسح كل السجل" } else { "All history erased" },
        "toast_shortcut_conflict" => if ar { "هذا الاختصار مستخدم بالفعل" } else { "This shortcut is already in use" },
        "toast_shortcut_needs_mod" => if ar { "الاختصار العام يتطلب Ctrl أو Alt أو Super" } else { "Global shortcut requires Ctrl, Alt, or Super" },
        "toast_shortcut_required" => if ar { "لا يمكن ترك اختصار الإظهار فارغاً" } else { "Show/hide shortcut cannot be empty" },
        "toast_links_cleaned_copied" => if ar { "نُسخ النص بعد تنظيف الروابط" } else { "Copied with cleaned links" },
        "toast_settings_saved" => if ar { "حُفظت الإعدادات" } else { "Settings saved" },
        "tooltip_copy" => if ar { "نسخ" } else { "Copy" },
        "unit_mb" => if ar { "م.ب" } else { "MB" },
        "shortcuts_wayland_note" => if ar {
            "على Wayland اضبط الاختصار العام من إعدادات النظام للأمر: clipdeck --toggle"
        } else {
            "On Wayland, bind your desktop shortcut to: clipdeck --toggle"
        },
        "preview_before" => if ar { "قبل" } else { "Before" },
        "preview_after" => if ar { "بعد · نظيف" } else { "After · clean" },
        "preview_removed_note" => if ar { "الأجزاء المشطوبة معاملات تتبّع، وحذفها لا يغيّر وجهة الرابط." } else { "Struck-through parts are tracking parameters; removing them doesn't change where the link goes." },
        "btn_copy" => if ar { "نسخ" } else { "Copy" },
        "btn_copy_paste" => if ar { "نسخ ولصق" } else { "Copy & paste" },
        "btn_copy_original" => if ar { "نسخ الأصلي" } else { "Copy original" },
        "btn_edit" => if ar { "تعديل" } else { "Edit" },
        "btn_save" => if ar { "حفظ" } else { "Save" },
        "btn_cancel" => if ar { "إلغاء" } else { "Cancel" },
        "btn_close" => if ar { "إغلاق" } else { "Close" },
        "preview_title_text" => if ar { "معاينة" } else { "Preview" },
        "preview_title_image" => if ar { "معاينة الصورة" } else { "Image preview" },
        "tooltip_pin" => if ar { "تثبيت" } else { "Pin" },
        "tooltip_unpin" => if ar { "إلغاء التثبيت" } else { "Unpin" },
        "tooltip_preview" => if ar { "معاينة" } else { "Preview" },
        "tooltip_delete" => if ar { "حذف" } else { "Delete" },
        "tooltip_open_url" => if ar { "فتح الرابط" } else { "Open link" },
        "menu_copy_original" => if ar { "نسخ الرابط الأصلي" } else { "Copy original link" },
        "menu_copy_clean_text" => if ar { "نسخ مع تنظيف الروابط" } else { "Copy with clean links" },
        "menu_edit" => if ar { "تعديل النص" } else { "Edit text" },
        "edit_title" => if ar { "تعديل العنصر" } else { "Edit clip" },
        "edit_hint" => if ar { "Ctrl+S للحفظ · Esc للإلغاء" } else { "Ctrl+S to save · Esc to cancel" },
        "edit_empty" => if ar { "لا شيء للحفظ — النص فارغ" } else { "Nothing to save — the text is empty" },
        "edit_discard_title" => if ar { "تجاهل التعديلات؟" } else { "Discard changes?" },
        "edit_discard_body" => if ar { "لم تُحفظ تعديلاتك على هذا العنصر وستضيع." } else { "Your edits to this clip haven't been saved and will be lost." },
        "btn_discard" => if ar { "تجاهل" } else { "Discard" },
        "btn_save_image" => if ar { "حفظ الصورة" } else { "Save image" },
        "toast_saved_image" => if ar { "حُفظت الصورة" } else { "Image saved" },
        "confirm_clear_title" => if ar { "مسح العناصر غير المثبّتة؟" } else { "Clear unpinned items?" },
        "confirm_clear_body" => if ar { "ستُحذف كل العناصر غير المثبّتة نهائياً. المثبّتة ستبقى كما هي." } else { "Every unpinned item will be permanently deleted. Pinned items are kept." },
        "confirm_clear_btn" => if ar { "مسح" } else { "Clear" },
        "confirm_clear_all_title" => if ar { "مسح كل البيانات؟" } else { "Erase all data?" },
        "confirm_clear_all_body" => if ar { "سيُحذف كل ما في السجل نهائياً، بما في ذلك العناصر المثبّتة." } else { "Every item in your history will be permanently deleted, including pinned ones." },
        "confirm_clear_all_btn" => if ar { "مسح الكل" } else { "Erase everything" },
        "confirm_quit_title" => if ar { "إنهاء ClipDeck؟" } else { "Quit ClipDeck?" },
        "confirm_quit_body" => if ar { "سيتوقّف حفظ الحافظة واختصار الفتح حتى تشغّله مجدداً. لإخفاء النافذة فقط اضغط Esc." } else { "Clipboard history and shortcuts will stop until you open ClipDeck again. Press Esc to hide instead." },
        "confirm_quit_btn" => if ar { "إنهاء" } else { "Quit" },
        "page_general_sub" => if ar { "المظهر وسلوك النافذة والسجل." } else { "Appearance, window behaviour and history." },
        "page_shortcuts_sub" => if ar { "انقر على اختصار ثم اضغط التركيبة الجديدة." } else { "Click a shortcut, then press the new combination." },
        "page_privacy_sub" => if ar { "كل شيء يُحفظ على جهازك فقط. لا شيء يُرسل إلى الإنترنت." } else { "Everything stays on this computer. Nothing is ever sent online." },
        "group_appearance" => if ar { "المظهر" } else { "Appearance" },
        "group_behavior" => if ar { "السلوك" } else { "Behaviour" },
        "group_history" => if ar { "السجل" } else { "History" },
        "group_global" => if ar { "اختصارات عامة" } else { "Global" },
        "group_in_card" => if ar { "داخل النافذة" } else { "In the window" },
        "group_overview" => if ar { "نظرة عامة" } else { "Overview" },
        "group_links" => if ar { "الروابط" } else { "Links" },
        "group_data" => if ar { "البيانات" } else { "Data" },
        "label_language" => if ar { "اللغة" } else { "Language" },
        "lang_ar" => "العربية",
        "lang_en" => "English",
        "label_theme" => if ar { "المظهر" } else { "Theme" },
        "theme_system" => if ar { "حسب النظام" } else { "Match system" },
        "theme_dark" => if ar { "داكن" } else { "Dark" },
        "theme_light" => if ar { "فاتح" } else { "Light" },
        "label_popup_position" => if ar { "موضع النافذة" } else { "Window position" },
        "pos_cursor" => if ar { "قرب المؤشر" } else { "Near the pointer" },
        "pos_center" => if ar { "وسط الشاشة" } else { "Screen center" },
        "pos_top_center" => if ar { "أعلى الوسط" } else { "Top center" },
        "label_auto_paste" => if ar { "لصق تلقائي عند الاختيار" } else { "Paste on select" },
        "hint_auto_paste" => if ar { "يلصق في التطبيق السابق مباشرة، ويستخدم Ctrl+Shift+V في الطرفيات." } else { "Pastes straight into the previous app; uses Ctrl+Shift+V in terminals." },
        "label_autostart" => if ar { "التشغيل مع بدء الجلسة" } else { "Start with session" },
        "label_confirm_clear" => if ar { "التأكيد قبل المسح" } else { "Confirm before clearing" },
        "label_max_items" => if ar { "عدد العناصر المحفوظة" } else { "Items to keep" },
        "label_save_images" => if ar { "حفظ الصور ولقطات الشاشة" } else { "Save images and screenshots" },
        "label_max_image_mb" => if ar { "أقصى حجم للصورة" } else { "Max image size" },
        "sc_global_toggle" => if ar { "إظهار / إخفاء ClipDeck" } else { "Show / hide ClipDeck" },
        "sc_global_pause" => if ar { "إيقاف / استئناف التسجيل" } else { "Pause / resume recording" },
        "sc_pin_item" => if ar { "تثبيت العنصر المحدد" } else { "Pin selected item" },
        "sc_preview_item" => if ar { "معاينة العنصر المحدد" } else { "Preview selected item" },
        "sc_delete_item" => if ar { "حذف العنصر المحدد" } else { "Delete selected item" },
        "sc_clear_unpinned" => if ar { "مسح غير المثبّت" } else { "Clear unpinned" },
        "sc_open_settings" => if ar { "فتح الإعدادات" } else { "Open settings" },
        "recorder_press_keys" => if ar { "اضغط الاختصار…" } else { "Press keys…" },
        "recorder_empty" => if ar { "غير معيّن" } else { "Not set" },
        "btn_reset_shortcuts" => if ar { "استعادة الافتراضي" } else { "Restore defaults" },
        "stat_total" => if ar { "عنصر" } else { "items" },
        "stat_pinned" => if ar { "مثبّت" } else { "pinned" },
        "stat_images" => if ar { "صورة" } else { "images" },
        "stat_disk" => if ar { "على القرص" } else { "on disk" },
        "privacy_secret_note" => if ar { "ما تنسخه من مديري كلمات المرور (KeePassXC وغيره) لا يُحفظ أبداً." } else { "Anything copied from a password manager (KeePassXC and others) is never saved." },
        "label_clean_links" => if ar { "إزالة التتبّع من الروابط المنسوخة" } else { "Remove tracking from copied links" },
        "label_clean_clipboard" => if ar { "وضع الرابط النظيف في الحافظة" } else { "Put the clean link on the clipboard" },
        "label_trackers_total" => if ar { "معاملات تتبّع حُذفت حتى الآن" } else { "Trackers removed so far" },
        "btn_open_folder" => if ar { "فتح المجلد" } else { "Open" },
        "btn_clear_unpinned_now" => if ar { "مسح غير المثبّت…" } else { "Clear unpinned…" },
        "btn_clear_all" => if ar { "مسح الكل…" } else { "Erase all…" },
        "about_session" => if ar { "الجلسة" } else { "Session" },
        "about_license" => if ar { "مفتوح المصدر — رخصة MIT" } else { "Open source — MIT License" },
        "tray_pause" => if ar { "إيقاف التسجيل مؤقتاً" } else { "Pause recording" },
        "tray_resume" => if ar { "استئناف التسجيل" } else { "Resume recording" },
        "tray_clear_unpinned" => if ar { "مسح غير المثبّت" } else { "Clear unpinned" },
        "tray_settings" => if ar { "الإعدادات…" } else { "Settings…" },
        "menu_keep_open" => if ar { "إبقاء النافذة مفتوحة" } else { "Keep window open" },
        "menu_pause" => if ar { "إيقاف التسجيل مؤقتاً" } else { "Pause recording" },
        "menu_resume" => if ar { "استئناف التسجيل" } else { "Resume recording" },
        "menu_clear_unpinned" => if ar { "مسح غير المثبّت…" } else { "Clear unpinned…" },
        "menu_settings" => if ar { "الإعدادات…" } else { "Settings…" },
        "menu_quit" => if ar { "إنهاء ClipDeck" } else { "Quit ClipDeck" },
        "settings_title" => if ar { "إعدادات ClipDeck" } else { "ClipDeck Settings" },
        "nav_general" => if ar { "عام" } else { "General" },
        "nav_shortcuts" => if ar { "الاختصارات" } else { "Shortcuts" },
        "nav_privacy" => if ar { "الخصوصية والتخزين" } else { "Privacy & storage" },
        "nav_about" => if ar { "حول" } else { "About" },
        "tray_open" => if ar { "فتح ClipDeck" } else { "Open ClipDeck" },
        "tray_recent" => if ar { "الأحدث" } else { "Recent" },
        "tray_empty" => if ar { "لا عناصر بعد" } else { "No items yet" },
        "tray_quit" => if ar { "إنهاء" } else { "Quit" },
        _ => "",
    }
}

pub fn tr_count(key: &str, lang: &str, count: usize) -> String {
    let ar = lang == "ar";
    match key {
        "footer_items" => {
            if count == 1 {
                if ar { "عنصر واحد".into() } else { "1 item".into() }
            } else if ar {
                format!("{count} عنصر")
            } else {
                format!("{count} items")
            }
        }
        "chars_count" => if ar { format!("{count} حرف") } else { format!("{count} chars") },
        "words_count" => {
            if ar {
                match count {
                    1 => "كلمة واحدة".into(),
                    2 => "كلمتان".into(),
                    _ => format!("{count} كلمة"),
                }
            } else if count == 1 {
                "1 word".into()
            } else {
                format!("{count} words")
            }
        }
        "lines_count" => {
            if ar {
                match count {
                    1 => "سطر واحد".into(),
                    2 => "سطران".into(),
                    _ => format!("{count} أسطر"),
                }
            } else if count == 1 {
                "1 line".into()
            } else {
                format!("{count} lines")
            }
        }
        "meta_trackers_count" => {
            if count == 1 {
                if ar { "حُذف معامل تتبّع واحد".into() } else { "1 tracker removed".into() }
            } else if ar {
                format!("حُذف {count} من معاملات التتبّع")
            } else {
                format!("{count} trackers removed")
            }
        }
        "toast_link_cleaned" => {
            if count == 1 {
                if ar { "نُظّف الرابط — حُذف معامل تتبّع واحد".into() } else { "Link cleaned — 1 tracking parameter removed".into() }
            } else if ar {
                format!("نُظّف الرابط — حُذف {count} من معاملات التتبّع")
            } else {
                format!("Link cleaned — {count} tracking parameters removed")
            }
        }
        "toast_cleared" => {
            if count == 1 {
                if ar { "مُسح عنصر واحد".into() } else { "Cleared 1 item".into() }
            } else if ar {
                format!("مُسحت {count} عناصر")
            } else {
                format!("Cleared {count} items")
            }
        }
        _ => count.to_string(),
    }
}

#[derive(Debug, Clone, Copy)]
struct LocalDateTime {
    year: i32,
    month: usize, // 0..11
    day: i32,
    wday: usize, // 0=Sun..6=Sat
    hour: i32,
    min: i32,
    sec: i32,
    yday: i32,
}

fn to_local_dt(ts: f64) -> LocalDateTime {
    #[cfg(unix)]
    {
        let secs = ts.floor() as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&secs, &mut tm) };
        LocalDateTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon.clamp(0, 11)) as usize,
            day: tm.tm_mday,
            wday: (tm.tm_wday.clamp(0, 6)) as usize,
            hour: tm.tm_hour,
            min: tm.tm_min,
            sec: tm.tm_sec,
            yday: tm.tm_yday,
        }
    }
    #[cfg(not(unix))]
    {
        // Pure-Rust O(1) civil calendar decomposition (Howard Hinnant algorithm)
        let secs = ts.floor() as i64;
        let days = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = (yoe as i64) + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as i32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as usize;
        let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
        let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
        let cum = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let yday = cum[m - 1] + d - 1 + if is_leap && m > 2 { 1 } else { 0 };
        let wday = ((days + 4).rem_euclid(7)) as usize;
        LocalDateTime {
            year,
            month: m - 1,
            day: d,
            wday,
            hour: (sod / 3600) as i32,
            min: ((sod % 3600) / 60) as i32,
            sec: (sod % 60) as i32,
            yday,
        }
    }
}

fn days_diff(now_dt: LocalDateTime, dt: LocalDateTime) -> i32 {
    if now_dt.year == dt.year {
        return now_dt.yday - dt.yday;
    }
    (now_dt.year - dt.year) * 365 + (now_dt.yday - dt.yday)
}

pub fn section_key(ts: f64, now: f64) -> &'static str {
    let days = days_diff(to_local_dt(now), to_local_dt(ts));
    if days <= 0 {
        "today"
    } else if days == 1 {
        "yesterday"
    } else if days < 7 {
        "week"
    } else {
        "older"
    }
}

pub fn format_row_time(ts: f64, lang: &str, now: f64) -> String {
    let delta = (now - ts).max(0.0);
    let dt = to_local_dt(ts);
    let now_dt = to_local_dt(now);
    let ar = lang == "ar";
    if delta < 60.0 {
        return if ar { "الآن".into() } else { "Just now".into() };
    }
    if delta < 3600.0 {
        let mins = (delta / 60.0) as u32;
        if ar {
            return match mins {
                1 => "منذ دقيقة".into(),
                2 => "منذ دقيقتين".into(),
                _ => format!("منذ {mins} دقيقة"),
            };
        }
        return format!("{mins} min ago");
    }
    let clock = format!("{:02}:{:02}", dt.hour, dt.min);
    match section_key(ts, now) {
        "today" | "yesterday" => clock,
        "week" => {
            let day = if ar { AR_DAYS[dt.wday] } else { EN_DAYS[dt.wday] };
            format!("{day} {clock}")
        }
        _ => {
            let month = if ar { AR_MONTHS[dt.month] } else { EN_MONTHS[dt.month] };
            if ar {
                if dt.year != now_dt.year {
                    format!("{} {month} {}", dt.day, dt.year)
                } else {
                    format!("{} {month}", dt.day)
                }
            } else if dt.year != now_dt.year {
                format!("{month} {}, {}", dt.day, dt.year)
            } else {
                format!("{month} {}", dt.day)
            }
        }
    }
}

pub fn format_full_datetime(ts: f64, lang: &str) -> String {
    let dt = to_local_dt(ts);
    if lang == "ar" {
        format!(
            "{} {} {} — {:02}:{:02}:{:02}",
            dt.day, AR_MONTHS[dt.month], dt.year, dt.hour, dt.min, dt.sec
        )
    } else {
        format!(
            "{} {}, {} · {:02}:{:02}:{:02}",
            EN_MONTHS[dt.month], dt.day, dt.year, dt.hour, dt.min, dt.sec
        )
    }
}

pub fn format_bytes(size: usize, lang: &str) -> String {
    let units = if lang == "ar" {
        ["بايت", "ك.ب", "م.ب", "ج.ب"]
    } else {
        ["B", "KB", "MB", "GB"]
    };
    let mut val = size as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < units.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{size} {}", units[0])
    } else if val < 100.0 {
        format!("{val:.1} {}", units[idx])
    } else {
        format!("{val:.0} {}", units[idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_singular_and_bytes() {
        assert_eq!(tr_count("footer_items", "en", 1), "1 item");
        assert_eq!(tr_count("footer_items", "en", 5), "5 items");
        assert_eq!(tr_count("footer_items", "ar", 1), "عنصر واحد");
        assert_eq!(tr_count("words_count", "en", 1), "1 word");
        assert_eq!(tr_count("words_count", "ar", 2), "كلمتان");
        assert_eq!(tr_count("meta_trackers_count", "en", 3), "3 trackers removed");
        assert_eq!(format_bytes(176 * 1024, "en"), "176 KB");
        assert_eq!(format_bytes(1536, "en"), "1.5 KB");
    }

    #[test]
    fn test_all_toast_and_ui_keys_present_in_both_languages() {
        let keys = [
            "toast_pinned",
            "toast_unpinned",
            "toast_deleted",
            "toast_undo",
            "toast_paused",
            "toast_resumed",
            "toast_secret_skipped",
            "toast_original_copied",
            "toast_edited",
            "toast_edit_empty",
            "toast_edit_too_long",
            "toast_cleared_all",
            "toast_shortcut_conflict",
            "toast_shortcut_needs_mod",
            "toast_shortcut_required",
            "toast_links_cleaned_copied",
            "toast_settings_saved",
            "toast_saved_image",
            "tooltip_copy",
            "tooltip_open_url",
            "unit_mb",
            "shortcuts_wayland_note",
        ];
        for key in keys {
            assert!(!tr(key, "ar").is_empty(), "missing ar key: {key}");
            assert!(!tr(key, "en").is_empty(), "missing en key: {key}");
        }
    }
}
