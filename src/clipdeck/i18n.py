"""Bilingual localization (Arabic RTL & English LTR) and time/size formatting."""

from __future__ import annotations

import time
from datetime import datetime

TRANSLATIONS: dict[str, dict[str, str]] = {
    "ar": {
        "app_name": "ClipDeck",
        "app_tagline": "مدير حافظة سريع وخاص لنظام لينكس",
        "search_placeholder": "ابحث في الحافظة",
        "filter_all": "الكل",
        "filter_pinned": "المثبّتة",
        "filter_text": "نصوص",
        "filter_images": "صور",
        "section_pinned": "المثبّتة",
        "section_today": "اليوم",
        "section_yesterday": "أمس",
        "section_week": "هذا الأسبوع",
        "section_older": "أقدم",
        "kind_text": "نص",
        "kind_link": "رابط",
        "kind_code": "كود",
        "kind_email": "بريد",
        "kind_color": "لون",
        "kind_image": "صورة",
        "kind_short_link": "رابط مختصر",
        "meta_tracking_removed": "أُزيل التتبّع",
        "meta_trackers_count": "حُذف {count} من معاملات التتبّع",
        "meta_trackers_count_one": "حُذف معامل تتبّع واحد",
        "menu_copy_original": "نسخ الرابط الأصلي",
        "menu_copy_clean_text": "نسخ مع تنظيف الروابط",
        "toast_link_cleaned": "نُظّف الرابط — حُذف {count} من معاملات التتبّع",
        "toast_link_cleaned_one": "نُظّف الرابط — حُذف معامل تتبّع واحد",
        "toast_original_copied": "نُسخ الرابط الأصلي",
        "toast_text_links_cleaned": "نُسخ النص مع تنظيف {count} من الروابط",
        "toast_text_links_cleaned_one": "نُسخ النص مع تنظيف رابط واحد",
        "preview_before": "قبل",
        "preview_after": "بعد · نظيف",
        "preview_removed_note": "الأجزاء المشطوبة معاملات تتبّع، وحذفها لا يغيّر وجهة الرابط.",
        "preview_unwrapped": "استُخرج الرابط الحقيقي من رابط تحويل عبر {host}.",
        "btn_copy_original": "نسخ الأصلي",
        "group_links": "الروابط",
        "label_clean_links": "إزالة التتبّع من الروابط المنسوخة",
        "hint_clean_links": "يوتيوب وX وإنستغرام وتيك توك وفيسبوك وغيرها، إضافة إلى utm_ وfbclid في أي موقع. كل ذلك على جهازك.",
        "label_clean_clipboard": "وضع الرابط النظيف في الحافظة",
        "hint_clean_clipboard": "ما تلصقه يكون نظيفاً مباشرة. يحدث فقط عند نسخ رابط واحد.",
        "label_trackers_total": "معاملات تتبّع حُذفت حتى الآن",
        "tooltip_copy": "نسخ فقط (بدون لصق)",
        "tooltip_pin": "تثبيت",
        "tooltip_unpin": "إلغاء التثبيت",
        "tooltip_pinned": "مثبّت",
        "tooltip_open_url": "فتح الرابط",
        "tooltip_preview": "معاينة",
        "tooltip_delete": "حذف",
        "tooltip_more": "المزيد",
        "active_in_clipboard": "في الحافظة",
        "copied_label": "تم النسخ",
        "menu_keep_open": "إبقاء النافذة مفتوحة",
        "menu_pause": "إيقاف التسجيل مؤقتاً",
        "menu_resume": "استئناف التسجيل",
        "menu_clear_unpinned": "مسح غير المثبّت…",
        "menu_settings": "الإعدادات…",
        "menu_quit": "إنهاء ClipDeck",
        "status_paused": "التسجيل متوقف — لن يُحفظ ما تنسخه الآن.",
        "status_resume": "استئناف",
        "footer_items": "{count} عنصر",
        "footer_items_one": "عنصر واحد",
        "footer_keep_open": "تبقى مفتوحة",
        "empty_title": "لا شيء هنا بعد",
        "empty_subtitle": "انسخ نصاً أو صورة وسيظهر هنا.\nاضغط {shortcut} لفتح ClipDeck في أي وقت.",
        "empty_search_title": "لا نتائج لـ «{query}»",
        "empty_search_subtitle": "جرّب كلمة أخرى أو غيّر الفلتر.",
        "empty_pinned_title": "لا عناصر مثبّتة",
        "empty_pinned_subtitle": "ثبّت ما تستخدمه كثيراً ليبقى في الأعلى ولا يُحذف تلقائياً.",
        "load_more": "اسحب للأسفل لعرض المزيد",
        "confirm_clear_title": "مسح العناصر غير المثبّتة؟",
        "confirm_clear_body": "ستُحذف كل العناصر غير المثبّتة نهائياً. المثبّتة ستبقى كما هي.",
        "confirm_clear_btn": "مسح",
        "hint_paste": "لصق",
        "hint_copy": "نسخ",
        "hint_copy_only": "نسخ فقط",
        "hint_quick": "اختيار سريع",
        "hint_close": "إغلاق",
        "toast_pinned": "تم التثبيت",
        "toast_unpinned": "أُلغي التثبيت",
        "toast_deleted": "حُذف العنصر",
        "toast_undo": "تراجع",
        "toast_cleared": "مُسحت {count} عناصر",
        "toast_cleared_one": "مُسح عنصر واحد",
        "toast_paused": "التسجيل متوقف مؤقتاً",
        "toast_resumed": "استؤنف التسجيل",
        "toast_secret_skipped": "لم يُحفظ: نُسخ من مدير كلمات المرور",
        "toast_hotkey_error": "تعذّر حجز الاختصار {shortcut} — ربما يستخدمه تطبيق آخر",
        "toast_saved_image": "حُفظت الصورة",
        "chars_count": "{count} حرف",
        "words_count": "{count} كلمة",
        "lines_count": "{count} أسطر",
        # Preview
        "preview_title_text": "معاينة",
        "preview_title_image": "معاينة الصورة",
        "preview_truncated_note": "عُرض أول {shown} حرف لسرعة الاستجابة — النسخ واللصق يشملان النص الكامل.",
        "btn_show_full_text": "عرض النص كاملاً",
        "btn_edit": "تعديل",
        "menu_edit": "تعديل النص",
        "edit_title": "تعديل العنصر",
        "edit_hint": "Ctrl+S للحفظ · Esc للإلغاء",
        "edit_too_long": "النص أطول من الحد المسموح ({limit} حرف)",
        "edit_empty": "لا شيء للحفظ — النص فارغ",
        "edit_discard_title": "تجاهل التعديلات؟",
        "edit_discard_body": "لم تُحفظ تعديلاتك على هذا العنصر وستضيع.",
        "btn_discard": "تجاهل",
        "toast_edited": "حُفظ التعديل",
        "btn_copy": "نسخ",
        "btn_copy_paste": "نسخ ولصق",
        "btn_save_image": "حفظ باسم…",
        "btn_close": "إغلاق",
        "save_image_dialog_title": "حفظ الصورة",
        # Settings
        "settings_title": "إعدادات ClipDeck",
        "nav_general": "عام",
        "nav_shortcuts": "الاختصارات",
        "nav_privacy": "الخصوصية والتخزين",
        "nav_about": "حول",
        "page_general_sub": "المظهر وسلوك النافذة والسجل.",
        "page_shortcuts_sub": "انقر على اختصار ثم اضغط التركيبة الجديدة.",
        "page_privacy_sub": "كل شيء يُحفظ على جهازك فقط. لا شيء يُرسل إلى الإنترنت.",
        "group_appearance": "المظهر",
        "group_behavior": "السلوك",
        "group_history": "السجل",
        "group_global": "اختصارات عامة",
        "group_in_card": "داخل النافذة",
        "group_overview": "نظرة عامة",
        "group_data": "البيانات",
        "label_language": "اللغة",
        "lang_ar": "العربية",
        "lang_en": "English",
        "label_theme": "المظهر",
        "theme_system": "حسب النظام",
        "theme_dark": "داكن",
        "theme_light": "فاتح",
        "label_popup_position": "موضع النافذة",
        "pos_cursor": "قرب المؤشر",
        "pos_center": "وسط الشاشة",
        "pos_top_center": "أعلى الوسط",
        "label_auto_paste": "لصق تلقائي عند الاختيار",
        "hint_auto_paste": "يلصق في التطبيق السابق مباشرة، ويستخدم Ctrl+Shift+V في الطرفيات.",
        "label_autostart": "التشغيل مع بدء الجلسة",
        "label_save_images": "حفظ الصور ولقطات الشاشة",
        "label_confirm_clear": "التأكيد قبل المسح",
        "label_max_items": "عدد العناصر المحفوظة",
        "hint_max_items": "العناصر المثبّتة لا تُحذف أبداً.",
        "label_max_image_mb": "أقصى حجم للصورة",
        "unit_mb": " م.ب",
        "shortcuts_wayland_note": "في Wayland لا يمكن للتطبيقات حجز اختصار عام. اربط الأمر clipdeck --toggle من إعدادات لوحة المفاتيح في سطح المكتب.",
        "sc_global_toggle": "إظهار / إخفاء ClipDeck",
        "sc_global_pause": "إيقاف / استئناف التسجيل",
        "sc_pin_item": "تثبيت العنصر المحدد",
        "sc_delete_item": "حذف العنصر المحدد",
        "sc_preview_item": "معاينة العنصر المحدد",
        "sc_clear_unpinned": "مسح غير المثبّت",
        "sc_open_settings": "فتح الإعدادات",
        "recorder_press_keys": "اضغط الاختصار…",
        "recorder_empty": "غير معيّن",
        "btn_reset_shortcuts": "استعادة الافتراضي",
        "btn_save": "حفظ",
        "btn_cancel": "إلغاء",
        "stat_total": "عنصر",
        "stat_pinned": "مثبّت",
        "stat_images": "صورة",
        "stat_disk": "على القرص",
        "label_data_folder": "مجلد البيانات",
        "btn_open_folder": "فتح المجلد",
        "label_clear_unpinned": "مسح غير المثبّت",
        "hint_clear_unpinned": "يحذف السجل ويبقي العناصر المثبّتة.",
        "btn_clear_unpinned_now": "مسح…",
        "label_clear_all": "مسح كل البيانات",
        "hint_clear_all": "يحذف كل شيء بما في ذلك المثبّت. لا يمكن التراجع.",
        "btn_clear_all": "مسح الكل…",
        "confirm_clear_all_title": "مسح كل البيانات؟",
        "confirm_clear_all_body": "سيُحذف كل ما في السجل نهائياً، بما في ذلك العناصر المثبّتة.",
        "confirm_clear_all_btn": "مسح الكل",
        "privacy_secret_note": "ما تنسخه من مديري كلمات المرور (KeePassXC وغيره) لا يُحفظ أبداً.",
        "about_version": "الإصدار {version}",
        "about_session": "الجلسة",
        "about_license": "مفتوح المصدر — رخصة MIT",
        # Tray
        "tray_open": "فتح ClipDeck",
        "tray_recent": "الأحدث",
        "tray_empty": "لا عناصر بعد",
        "tray_pause": "إيقاف التسجيل مؤقتاً",
        "tray_resume": "استئناف التسجيل",
        "tray_clear_unpinned": "مسح غير المثبّت",
        "tray_settings": "الإعدادات…",
        "tray_quit": "إنهاء",
        "tray_tooltip_active": "ClipDeck — {shortcut}",
        "tray_tooltip_paused": "ClipDeck — التسجيل متوقف",
        "shortcut_conflict_title": "اختصار مكرر",
        "shortcut_conflict_body": "الاختصار {shortcut} مستخدم لأكثر من إجراء. اختر اختصاراً مختلفاً.",
    },
    "en": {
        "app_name": "ClipDeck",
        "app_tagline": "A fast, private clipboard manager for Linux",
        "search_placeholder": "Search clipboard",
        "filter_all": "All",
        "filter_pinned": "Pinned",
        "filter_text": "Text",
        "filter_images": "Images",
        "section_pinned": "Pinned",
        "section_today": "Today",
        "section_yesterday": "Yesterday",
        "section_week": "This week",
        "section_older": "Older",
        "kind_text": "Text",
        "kind_link": "Link",
        "kind_code": "Code",
        "kind_email": "Email",
        "kind_color": "Color",
        "kind_image": "Image",
        "kind_short_link": "short link",
        "meta_tracking_removed": "Tracking removed",
        "meta_trackers_count": "{count} tracking parameters removed",
        "meta_trackers_count_one": "1 tracking parameter removed",
        "menu_copy_original": "Copy original link",
        "menu_copy_clean_text": "Copy with clean links",
        "toast_link_cleaned": "Link cleaned — {count} tracking parameters removed",
        "toast_link_cleaned_one": "Link cleaned — 1 tracking parameter removed",
        "toast_original_copied": "Original link copied",
        "toast_text_links_cleaned": "Copied with {count} links cleaned",
        "toast_text_links_cleaned_one": "Copied with 1 link cleaned",
        "preview_before": "Before",
        "preview_after": "After · clean",
        "preview_removed_note": "Struck-through parts are tracking parameters; removing them doesn't change where the link goes.",
        "preview_unwrapped": "The real link was unwrapped from a {host} redirect.",
        "btn_copy_original": "Copy original",
        "group_links": "Links",
        "label_clean_links": "Remove tracking from copied links",
        "hint_clean_links": "YouTube, X, Instagram, TikTok, Facebook and more — plus utm_ and fbclid on any site. All on this computer.",
        "label_clean_clipboard": "Put the clean link on the clipboard",
        "hint_clean_clipboard": "What you paste is already clean. Only when you copy a single link.",
        "label_trackers_total": "Trackers removed so far",
        "tooltip_copy": "Copy only (don't paste)",
        "tooltip_pin": "Pin",
        "tooltip_unpin": "Unpin",
        "tooltip_pinned": "Pinned",
        "tooltip_open_url": "Open link",
        "tooltip_preview": "Preview",
        "tooltip_delete": "Delete",
        "tooltip_more": "More",
        "active_in_clipboard": "In clipboard",
        "copied_label": "Copied",
        "menu_keep_open": "Keep window open",
        "menu_pause": "Pause recording",
        "menu_resume": "Resume recording",
        "menu_clear_unpinned": "Clear unpinned…",
        "menu_settings": "Settings…",
        "menu_quit": "Quit ClipDeck",
        "status_paused": "Recording is paused — new copies aren't saved.",
        "status_resume": "Resume",
        "footer_items": "{count} items",
        "footer_items_one": "1 item",
        "footer_keep_open": "Stays open",
        "empty_title": "Nothing here yet",
        "empty_subtitle": "Copy some text or an image and it shows up here.\nPress {shortcut} to open ClipDeck anytime.",
        "empty_search_title": "No results for “{query}”",
        "empty_search_subtitle": "Try a different word or switch the filter.",
        "empty_pinned_title": "No pinned items",
        "empty_pinned_subtitle": "Pin what you use often — it stays on top and is never pruned.",
        "load_more": "Scroll for more",
        "confirm_clear_title": "Clear unpinned items?",
        "confirm_clear_body": "Every unpinned item will be permanently deleted. Pinned items are kept.",
        "confirm_clear_btn": "Clear",
        "hint_paste": "Paste",
        "hint_copy": "Copy",
        "hint_copy_only": "Copy only",
        "hint_quick": "Quick pick",
        "hint_close": "Close",
        "toast_pinned": "Pinned",
        "toast_unpinned": "Unpinned",
        "toast_deleted": "Item deleted",
        "toast_undo": "Undo",
        "toast_cleared": "Cleared {count} items",
        "toast_cleared_one": "Cleared 1 item",
        "toast_paused": "Recording paused",
        "toast_resumed": "Recording resumed",
        "toast_secret_skipped": "Not saved: copied from a password manager",
        "toast_hotkey_error": "Couldn't register {shortcut} — another app may be using it",
        "toast_saved_image": "Image saved",
        "chars_count": "{count} chars",
        "words_count": "{count} words",
        "lines_count": "{count} lines",
        # Preview
        "preview_title_text": "Preview",
        "preview_title_image": "Image preview",
        "preview_truncated_note": "Showing first {shown} chars for speed — Copy and Paste still use the full text.",
        "btn_show_full_text": "Load full text",
        "btn_edit": "Edit",
        "menu_edit": "Edit text",
        "edit_title": "Edit clip",
        "edit_hint": "Ctrl+S to save · Esc to cancel",
        "edit_too_long": "Too long — the limit is {limit} characters",
        "edit_empty": "Nothing to save — the text is empty",
        "edit_discard_title": "Discard changes?",
        "edit_discard_body": "Your edits to this clip haven't been saved and will be lost.",
        "btn_discard": "Discard",
        "toast_edited": "Changes saved",
        "btn_copy": "Copy",
        "btn_copy_paste": "Copy & paste",
        "btn_save_image": "Save as…",
        "btn_close": "Close",
        "save_image_dialog_title": "Save image",
        # Settings
        "settings_title": "ClipDeck Settings",
        "nav_general": "General",
        "nav_shortcuts": "Shortcuts",
        "nav_privacy": "Privacy & storage",
        "nav_about": "About",
        "page_general_sub": "Appearance, window behaviour and history.",
        "page_shortcuts_sub": "Click a shortcut, then press the new combination.",
        "page_privacy_sub": "Everything stays on this computer. Nothing is ever sent online.",
        "group_appearance": "Appearance",
        "group_behavior": "Behaviour",
        "group_history": "History",
        "group_global": "Global",
        "group_in_card": "In the window",
        "group_overview": "Overview",
        "group_data": "Data",
        "label_language": "Language",
        "lang_ar": "العربية",
        "lang_en": "English",
        "label_theme": "Theme",
        "theme_system": "Match system",
        "theme_dark": "Dark",
        "theme_light": "Light",
        "label_popup_position": "Window position",
        "pos_cursor": "Near the pointer",
        "pos_center": "Screen center",
        "pos_top_center": "Top center",
        "label_auto_paste": "Paste on select",
        "hint_auto_paste": "Pastes straight into the previous app; uses Ctrl+Shift+V in terminals.",
        "label_autostart": "Start with session",
        "label_save_images": "Save images and screenshots",
        "label_confirm_clear": "Confirm before clearing",
        "label_max_items": "Items to keep",
        "hint_max_items": "Pinned items are never removed.",
        "label_max_image_mb": "Max image size",
        "unit_mb": " MB",
        "shortcuts_wayland_note": "Wayland doesn't let apps grab global shortcuts. Bind clipdeck --toggle in your desktop's keyboard settings instead.",
        "sc_global_toggle": "Show / hide ClipDeck",
        "sc_global_pause": "Pause / resume recording",
        "sc_pin_item": "Pin selected item",
        "sc_delete_item": "Delete selected item",
        "sc_preview_item": "Preview selected item",
        "sc_clear_unpinned": "Clear unpinned",
        "sc_open_settings": "Open settings",
        "recorder_press_keys": "Press keys…",
        "recorder_empty": "Not set",
        "btn_reset_shortcuts": "Restore defaults",
        "btn_save": "Save",
        "btn_cancel": "Cancel",
        "stat_total": "items",
        "stat_pinned": "pinned",
        "stat_images": "images",
        "stat_disk": "on disk",
        "label_data_folder": "Data folder",
        "btn_open_folder": "Open",
        "label_clear_unpinned": "Clear unpinned",
        "hint_clear_unpinned": "Removes history but keeps pinned items.",
        "btn_clear_unpinned_now": "Clear…",
        "label_clear_all": "Erase all data",
        "hint_clear_all": "Deletes everything, including pinned items. Can't be undone.",
        "btn_clear_all": "Erase…",
        "confirm_clear_all_title": "Erase all data?",
        "confirm_clear_all_body": "Every item in your history will be permanently deleted, including pinned ones.",
        "confirm_clear_all_btn": "Erase everything",
        "privacy_secret_note": "Anything copied from a password manager (KeePassXC and others) is never saved.",
        "about_version": "Version {version}",
        "about_session": "Session",
        "about_license": "Open source — MIT License",
        # Tray
        "tray_open": "Open ClipDeck",
        "tray_recent": "Recent",
        "tray_empty": "No items yet",
        "tray_pause": "Pause recording",
        "tray_resume": "Resume recording",
        "tray_clear_unpinned": "Clear unpinned",
        "tray_settings": "Settings…",
        "tray_quit": "Quit",
        "tray_tooltip_active": "ClipDeck — {shortcut}",
        "tray_tooltip_paused": "ClipDeck — recording paused",
        "shortcut_conflict_title": "Duplicate shortcut",
        "shortcut_conflict_body": "{shortcut} is assigned to more than one action. Pick a different one.",
    },
}

_AR_MONTHS = (
    "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو",
    "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
)
_EN_MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
_AR_DAYS = ("الإثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت", "الأحد")
_EN_DAYS = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")


def tr(key: str, lang: str = "ar", **kwargs: object) -> str:
    """Translate a key in the requested language with safe fallback."""
    table = TRANSLATIONS.get(lang, TRANSLATIONS["en"])
    if kwargs.get("count") == 1 and f"{key}_one" in table:
        key = f"{key}_one"  # singular form ("1 item", not "1 items")
    text = table.get(key) or TRANSLATIONS["en"].get(key) or key
    if kwargs:
        try:
            return text.format(**kwargs)
        except (KeyError, IndexError, ValueError):
            return text
    return text


def section_key(ts: float, now: float | None = None) -> str:
    """Bucket a timestamp into 'today' | 'yesterday' | 'week' | 'older'."""
    current = now if now is not None else time.time()
    d = datetime.fromtimestamp(ts).date()
    today = datetime.fromtimestamp(current).date()
    days = (today - d).days
    if days <= 0:
        return "today"
    if days == 1:
        return "yesterday"
    if days < 7:
        return "week"
    return "older"


def format_row_time(ts: float, lang: str = "ar", now: float | None = None) -> str:
    """Compact time for list rows; the date context comes from the section header."""
    current = now if now is not None else time.time()
    delta = max(0.0, current - ts)
    dt = datetime.fromtimestamp(ts)
    clock = dt.strftime("%H:%M")
    bucket = section_key(ts, current)
    if delta < 60:
        return "الآن" if lang == "ar" else "Just now"
    if delta < 3600:
        mins = int(delta // 60)
        if lang == "ar":
            return "منذ دقيقة" if mins == 1 else ("منذ دقيقتين" if mins == 2 else f"منذ {mins} دقيقة")
        return f"{mins} min ago"
    if bucket in ("today", "yesterday"):
        return clock
    if bucket == "week":
        day = (_AR_DAYS if lang == "ar" else _EN_DAYS)[dt.weekday()]
        return f"{day} {clock}"
    month = (_AR_MONTHS if lang == "ar" else _EN_MONTHS)[dt.month - 1]
    now_year = datetime.fromtimestamp(current).year
    if lang == "ar":
        return f"{dt.day} {month}" + (f" {dt.year}" if dt.year != now_year else "")
    return f"{month} {dt.day}" + (f", {dt.year}" if dt.year != now_year else "")


def format_relative_timestamp(ts: float, lang: str = "ar", now: float | None = None) -> str:
    """Relative time plus clock (kept for compatibility, used in tray & tooltips)."""
    rel = format_row_time(ts, lang, now)
    clock = datetime.fromtimestamp(ts).strftime("%H:%M")
    return rel if rel.endswith(clock) else f"{rel} · {clock}"


def format_full_datetime(ts: float, lang: str = "ar") -> str:
    """Full date and time for tooltips and previews."""
    dt = datetime.fromtimestamp(ts)
    if lang == "ar":
        return f"{dt.day} {_AR_MONTHS[dt.month - 1]} {dt.year} — {dt.strftime('%H:%M:%S')}"
    return f"{_EN_MONTHS[dt.month - 1]} {dt.day}, {dt.year} · {dt.strftime('%H:%M:%S')}"


def format_bytes(size: int, lang: str = "ar") -> str:
    """Human-readable file size."""
    units = ("بايت", "ك.ب", "م.ب", "ج.ب") if lang == "ar" else ("B", "KB", "MB", "GB")
    value = float(max(0, size))
    idx = 0
    while value >= 1024 and idx < len(units) - 1:
        value /= 1024.0
        idx += 1
    if idx == 0:
        return f"{int(value)} {units[0]}"
    return f"{value:.1f} {units[idx]}" if value < 100 else f"{value:.0f} {units[idx]}"
