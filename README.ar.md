<div dir="rtl">

<p align="center">
  <img src="assets/readme/hero.png" alt="ClipDeck" width="100%">
</p>

<p align="center">
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml"><img alt="Linux distros" src="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/releases/latest"><img alt="آخر إصدار" src="https://img.shields.io/github/v/release/dayahimour/clipdeck?color=F0764F&label=release"></a>
  <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/license-MIT-2B2A27"></a>
  <img alt="Python 3.10+" src="https://img.shields.io/badge/python-3.10%2B-2B2A27">
  <img alt="Linux" src="https://img.shields.io/badge/linux-X11%20%7C%20Wayland-2B2A27">
  <a href="https://x.com/DayaHimour"><img alt="Follow @DayaHimour on X" src="https://img.shields.io/badge/follow-%40DayaHimour-2B2A27?logo=x&logoColor=white"></a>
</p>

<p align="center">
  <b>سجل حافظة سريع وخاص لنظام لينكس، يُدار بلوحة المفاتيح.</b><br>
  نصوص وصور، تثبيت، بحث فوري — وكل رابط تنسخه يُنظَّف من التتبّع.
</p>

<p align="center">
  <a href="#التثبيت">التثبيت</a> ·
  <a href="#المميزات">المميزات</a> ·
  <a href="#تنظيف-الروابط">تنظيف الروابط</a> ·
  <a href="#الاختصارات">الاختصارات</a> ·
  <a href="#الخصوصية-والأمان">الخصوصية</a> ·
  <a href="#حل-المشكلات">حل المشكلات</a> ·
  <a href="README.md">English</a>
</p>

---

## التثبيت

أمر واحد، دون `sudo`، ويُثبَّت لمستخدمك فقط:

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash
```

ثم اضغط <kbd>Super</kbd>+<kbd>V</kbd>. من الآن يعمل ClipDeck تلقائياً مع كل جلسة.

<details>
<summary><b>ماذا يفعل المثبّت؟</b></summary>

<br>

1. يتحقق من Python 3.10+ ووحدة `venv` ومن PyQt6 كاملة (6.5 أو أحدث)، ويطبع الأمر المناسب لتوزيعتك إن نقص شيء.
2. ينشئ بيئة معزولة في `~/.local/share/clipdeck` (ويستخدم PyQt6 الخاصة بالتوزيعة إن كانت مناسبة).
3. يثبّت الأمر `clipdeck` في `~/.local/bin` مع أيقونة البرنامج ومدخل القائمة.
4. يفعّل التشغيل عند الدخول (خدمة systemd للمستخدم أو XDG autostart).
5. يسأل النظام عن المكتبات الناقصة لـ Qt ويطبع أمراً واحداً لتثبيتها، وينبّهك إلى المكوّنات الاختيارية: `libXtst` (اللصق التلقائي) و`wl-clipboard` (Wayland) وإضافة AppIndicator (GNOME).

لا يكتب أي شيء خارج مجلدك الشخصي.
</details>

<details>
<summary><b>التثبيت من نسخة المستودع</b></summary>

<br>

```bash
git clone https://github.com/dayahimour/clipdeck.git
cd clipdeck
./install.sh                 # أضف --no-autostart لإلغاء التشغيل التلقائي
```
</details>

<details>
<summary><b>مُختبَر على كل عائلات توزيعات لينكس</b></summary>

<br>

مع كل تعديل وكل أسبوع، تُثبّت حاوية جديدة من كل توزيعة أدناه ClipDeck بحساب مستخدم عادي عبر أمر التثبيت نفسه، ولا تفعل إلا ما يطلبه المثبّت، ثم تستخدم البرنامج: تنسخ نصاً (بالعربية أيضاً) ورابطاً فيه تتبّع وصورة، وتفتح النافذة وتغلقها بـ <kbd>Super</kbd>+<kbd>V</kbd>، وتتحقق من أن المعالج لا يُستهلك وهو خامل، ثم تُغلقه. [آخر النتائج](https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml).

| العائلة | مُختبَرة | على الأساس نفسه (مشمولة) |
| --- | --- | --- |
| Debian / Ubuntu | Ubuntu 22.04 · 24.04 · الأحدث، Debian 12 · 13، Linux Mint 22، **Kali** (مستخدم عادي وroot) | Pop!_OS وZorin وelementary وMX وParrot… |
| Fedora / RHEL | Fedora وAlmaLinux 9 | Rocky وCentOS Stream وNobara… |
| Arch | Arch Linux وManjaro | EndeavourOS وGaruda وCachyOS… |
| openSUSE | Tumbleweed وLeap 15.6 | |
| Alpine (musl) | Alpine — بحزمة PyQt6 الخاصة بها (`py3-qt6`) | |
| Void | Void Linux | |

إن نقص شيء (وحدة `venv`، أو إصدار أحدث من Python، أو مكتبة لـ Qt) يطبع المثبّت الأمر الدقيق لتوزيعتك — وهذا الأمر نفسه جزء مما يُختبر. توزيعة RHEL 10 ونسخها لا تحتوي جلسة X11 أصلاً: يُختبر فيها التثبيت والتشغيل، وتتبع الحافظة فيها عمود GNOME على Wayland في [دعم أسطح المكتب](#دعم-أسطح-المكتب). توزيعات أخرى (Gentoo وNixOS وSlackware…) ليست ضمن الاختبارات التلقائية بعد.
</details>

**التحديث:** أعد تشغيل أمر التثبيت نفسه. **الإزالة:** انظر [في الأسفل](#الإزالة).

---

## لماذا ClipDeck؟

بدأ ClipDeck من إزعاج يومي على لينكس: تنسخ شيئاً، ثم تنسخ غيره، فيضيع الأول — النص الذي نسخته قبل ساعة، لقطة الشاشة من الأمس، الأمر الذي احتجته مرة أخرى. أسطح مكتب لينكس لا تحتفظ إلا بآخر عنصر في الحافظة، والبرامج الموجودة بدت قديمة أو ثقيلة. ClipDeck يحتفظ بكل ما تنسخه، على بُعد اختصار واحد، دون أن يزعجك.

ثم جاء منظّف الروابط. مشاركة المنشورات من X كانت تعني أن كل رابط يحمل `?s=20&t=…`، ويوتيوب يضيف `?si=`، وإنستغرام `?igsh=`. كانت هناك [أداة ويب](https://dayahimour.org/ar/link-cleaner/) لهذا الغرض أصلاً — وبما أن ClipDeck يرى كل ما تنسخه، صار ينظّف الروابط قبل أن تلصقها.

---

## المميزات

### تجد أي شيء في ثانية

اضغط <kbd>Super</kbd>+<kbd>V</kbd>، اكتب بضعة أحرف، ثم <kbd>Enter</kbd>: يُلصق العنصر مباشرة في النافذة التي كنت تعمل فيها، وفي الطرفية يُرسل <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> تلقائياً. اضغط مطولاً على <kbd>Ctrl</kbd> لتظهر الأرقام، واختر أياً من أول تسعة عناصر بـ <kbd>Ctrl</kbd>+<kbd>1</kbd>–<kbd>9</kbd>.

### روابط بلا تتبّع

انسخ رابطاً من يوتيوب أو X أو إنستغرام أو تيك توك، فيختفي معرّف المشاركة قبل أن تلصقه. [التفاصيل في الأسفل.](#تنظيف-الروابط)

### يفهم كل ما تنسخه

الروابط تُعرض بشعار منصتها، والأكواد بخط ثابت العرض، والألوان بمعاينة حية، ويتعرّف على البريد ولقطات الشاشة. السجل مقسّم إلى **المثبّتة · اليوم · أمس · هذا الأسبوع · أقدم**، مع الوقت الدقيق عند التمرير ومعاينة كاملة للنصوص الطويلة والصور.

### ثبّت المهم

العناصر المثبّتة تبقى في الأعلى ولا تُحذف تلقائياً أبداً: الأوامر، العناوين، القوالب، وكل ما تلصقه يومياً.

### عدّل أي شيء

صحّح خطأً في أمر محفوظ، أو اختصر سجلاً طويلاً، أو عدّل مقطع كود قبل لصقه من جديد: افتح المعاينة واضغط **تعديل** (<kbd>Ctrl</kbd>+<kbd>E</kbd>). يعمل على أي نص منسوخ مهما كبر حجمه، حتى لو كان ميجابايت كاملاً، ويمكن التراجع عن الحفظ.

### متسامح مع الأخطاء

عند الحذف يظهر زر **تراجع** لخمس ثوانٍ، ومسح السجل يطلب تأكيداً دائماً. وكل الإجراءات متاحة بالزر الأيمن.

### يبدو كجزء من النظام

مظهر داكن أو فاتح أو حسب النظام. واجهة بالعربية (من اليمين لليسار) والإنجليزية. أيقونة لوحة واضحة بكل الأحجام، ومدخل في قائمة التطبيقات، ونافذة تظهر قرب المؤشر أو حيث تختار.

### خفيف

نحو **60 ميجابايت من الذاكرة الخاصة**، وثلاثة خيوط فقط، و**لا استهلاك للمعالج وهو خامل**: لا مؤقّتات فحص دوري ولا خيوط تستيقظ في الخلفية. السجلات الطويلة تُعرض تدريجياً، والنص الذي يبلغ ميجابايت لا يكلّف شيئاً تقريباً حتى تفتحه، والصور المصغّرة مخزّنة مؤقتاً، ولقطات الشاشة المكررة تُكتشف دون إعادة ترميز.

<p align="center">
  <img src="assets/screenshots/popup-dark.png" width="49%" alt="المظهر الداكن">
  <img src="assets/screenshots/popup-light.png" width="49%" alt="المظهر الفاتح">
</p>

---

## تنظيف الروابط

<p align="center">
  <img src="assets/readme/demo.gif" alt="رابط يوتيوب مع معرّف تتبّع يُنسخ فيُحفظ نظيفاً" width="88%">
</p>

أزرار المشاركة تضيف معرّفاً إلى الرابط: `?si=` في يوتيوب وسبوتيفاي، و`?igsh=` في إنستغرام، و`s=20&t=…` في X. هذا المعرّف يرافق الرابط إلى كل من ترسله إليه. ClipDeck يحذفه **على جهازك لحظة النسخ**، ويُبقي كل ما يغيّر ما يُفتح.

| | يُحذف | يبقى |
| --- | --- | --- |
| **YouTube** | `si` و`feature` و`pp` | `v` و`t` (الوقت) و`list` و`index` |
| **X / Twitter** | كل الذيل في المنشورات والحسابات؛ و`s` و`t` و`ref_src` في غيرها | كلمات البحث |
| **Instagram** | كل الذيل في المنشورات والريلز والقصص والحسابات | `img_index` (شريحة المعرض) |
| **TikTok** | `is_from_webapp` و`sender_device` ومعرّفات المشاركة | الفيديو |
| **Facebook** | `mibextid` و`__cft__` و`__tn__` و`ref` | المنشور |
| **Threads · LinkedIn · Reddit · Spotify** | معرّفات المشاركة والتتبّع الخاصة بكل منصة | المحتوى |
| **أي موقع آخر** | `utm_*` و`fbclid` و`gclid` و`msclkid` و`mc_eid` … | النطاق والمسار والمعاملات الحقيقية و`#المرساة` |

- **فكّ روابط التحويل دون إنترنت:** `google.com/url?q=…` و`l.facebook.com/l.php?u=…` و`youtube.com/redirect` وروابط LinkedIn وReddit وغيرها؛ فالوجهة الحقيقية موجودة داخل الرابط أصلاً.
- **حافظتك تحمل الرابط النظيف:** ما تلصقه بعدها يكون نظيفاً. يحدث هذا فقط عند نسخ رابط واحد، ولا يُعدَّل أي نص أبداً.
- **الرابط الأصلي على بُعد نقرة:** "نسخ الرابط الأصلي" من القائمة اليمنى أو من المعاينة.
- **دمج المكرر:** الفيديو نفسه إن شوركَ مرتين بمعرّفين مختلفين يبقى عنصراً واحداً.
- **الروابط المختصرة لا تُفتح أبداً:** توسيع `t.co` يحتاج إلى طلب شبكة، وClipDeck لا يرسل أي طلب.

يمكن إيقاف السلوكين من **الإعدادات ← الخصوصية والتخزين ← الروابط**، وهناك أيضاً عدّاد لما حُذف من معاملات التتبّع.

<p align="center">
  <img src="assets/readme/link-clean.png" width="78%" alt="قبل وبعد: معرّف المشاركة مشطوب">
</p>

---

## الاختصارات

كل الاختصارات قابلة للتغيير من **الإعدادات ← الاختصارات** بالنقر ثم الضغط. وهي مرتبطة بالمفتاح الفعلي، فتعمل حتى عند التبديل بين لوحة المفاتيح العربية والإنجليزية.

| الإجراء | الافتراضي |
| --- | --- |
| إظهار / إخفاء ClipDeck *(عام)* | <kbd>Super</kbd>+<kbd>V</kbd> |
| إيقاف / استئناف التسجيل *(عام)* | <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> |
| لصق العنصر المحدد | <kbd>Enter</kbd> · نقرة |
| نسخ دون لصق | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+نقرة · زر النسخ |
| اختيار سريع | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>9</kbd> |
| التنقل | <kbd>↑</kbd> <kbd>↓</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> <kbd>Home</kbd> <kbd>End</kbd> |
| الفلتر التالي / السابق | <kbd>Tab</kbd> · <kbd>Shift</kbd>+<kbd>Tab</kbd> |
| تثبيت / إلغاء التثبيت | <kbd>Ctrl</kbd>+<kbd>P</kbd> |
| معاينة | <kbd>Ctrl</kbd>+<kbd>O</kbd> |
| تعديل النص *(داخل المعاينة)* · حفظ | <kbd>Ctrl</kbd>+<kbd>E</kbd> · <kbd>Ctrl</kbd>+<kbd>S</kbd> |
| حذف (مع التراجع) | <kbd>Delete</kbd> |
| مسح غير المثبّت | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> |
| الإعدادات | <kbd>Ctrl</kbd>+<kbd>,</kbd> |
| مسح البحث · إغلاق | <kbd>Esc</kbd> |

## أوامر الطرفية

```bash
clipdeck                 # فتح النافذة (ويشغّل البرنامج إن لم يكن يعمل)
clipdeck --background    # التشغيل في اللوحة دون فتح النافذة
clipdeck --toggle        # إظهار / إخفاء — اربطه بمفتاح في Wayland
clipdeck --pause         # إيقاف / استئناف التسجيل
clipdeck --settings      # فتح الإعدادات
clipdeck --status        # عرض الحالة والجلسة وعدد العناصر
clipdeck --quit          # الإيقاف
```

---

## الخصوصية والأمان

- **محلي بالكامل.** لا اتصال بالشبكة، ولا قياس استخدام، ولا حسابات. السجل قاعدة SQLite في `~/.local/share/clipdeck`، والإعدادات ملف JSON في `~/.config/clipdeck`.
- **خاص افتراضياً.** المجلدان لا يصل إليهما إلا مستخدمك (`0700`)، ومقبس التحكم في مجلد التشغيل الخاص بك `$XDG_RUNTIME_DIR` ولا يقبل غيرك.
- **كلمات المرور لا تُحفظ.** ما يُعلّمه مدير كلمات المرور كسرّي (KeePassXC وKDE Wallet وBitwarden و1Password) يُتجاهل.
- **الروابط بلا تتبّع**، محلياً ودون فتحها أبداً.
- **أوقف التسجيل متى شئت** من النافذة أو أيقونة اللوحة أو <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>. البرنامج يبقى يعمل، لكنه يتوقف عن الحفظ.

<p align="center">
  <img src="assets/screenshots/settings-privacy.png" width="78%" alt="الإعدادات — الخصوصية والتخزين">
</p>

---

## دعم أسطح المكتب

| | X11 | Wayland — KDE وSway وHyprland | Wayland — GNOME |
| --- | :---: | :---: | :---: |
| التقاط النصوص والصور | ✓ | ✓ مع `wl-clipboard` | عندما تكون نافذة ClipDeck نشطة |
| الاختصار العام | ✓ مدمج | اربط `clipdeck --toggle` | اربط `clipdeck --toggle` |
| اللصق في النافذة السابقة | ✓ | ✓ مع `wtype` (wlroots) | نسخ فقط |
| أيقونة اللوحة | ✓ | ✓ | مع إضافة AppIndicator |

يُطوَّر ويُستخدم يومياً على XFCE (X11). مُركِّبات Wayland تقيّد التطبيقات الخلفية عمداً، والجدول يوضح ما يسمح به كل منها.

<details>
<summary><b>ربط الاختصار في Wayland</b></summary>

<br>

**GNOME:** الإعدادات ← لوحة المفاتيح ← اختصارات مخصصة ← الأمر `clipdeck --toggle`.
**KDE Plasma:** إعدادات النظام ← الاختصارات ← إضافة أمر ← `clipdeck --toggle`.
**Hyprland:** في `hyprland.conf`:

```conf
exec-once = clipdeck --background
bind = SUPER, V, exec, clipdeck --toggle
```

**Sway:** في `~/.config/sway/config`:

```conf
exec clipdeck --background
bindsym $mod+v exec clipdeck --toggle
```
</details>

---

## الإعدادات

كل شيء متاح من نافذة الإعدادات، والملف هو `~/.config/clipdeck/settings.json`.

<details>
<summary><b>كل الخيارات</b></summary>

<br>

| المفتاح | الافتراضي | |
| --- | --- | --- |
| `language` | لغة النظام | `"en"` أو `"ar"` |
| `theme` | `"system"` | `"system"` أو `"dark"` أو `"light"` |
| `auto_paste` | `true` | اللصق في النافذة السابقة عند الاختيار |
| `popup_position` | `"cursor"` | `"cursor"` أو `"center"` أو `"top_center"` |
| `max_history_items` | `250` | من 20 إلى 2000، والمثبّتة لا تُحسب |
| `save_images` | `true` | حفظ الصور ولقطات الشاشة |
| `max_image_mb` | `15` | الصور الأكبر تُتجاهل |
| `clean_links` | `true` | إزالة التتبّع من الروابط المنسوخة |
| `clean_clipboard` | `true` | وضع الرابط النظيف في الحافظة |
| `confirm_clear` | `true` | التأكيد قبل مسح السجل |
| `shortcuts` | — | `global_toggle` و`global_pause` و`pin_item` و`delete_item` و`preview_item` و`clear_unpinned` و`open_settings` |

القيمة الخاطئة تعود إلى قيمتها الافتراضية وحدها، وتبقى بقية إعداداتك كما هي.
</details>

---

## حل المشكلات

<details>
<summary><b>لا تظهر أيقونة اللوحة في GNOME</b></summary>

<br>

GNOME يخفي أيقونات اللوحة. ثبّت إضافة AppIndicator (`gnome-shell-extension-appindicator`) وفعّلها، ثم سجّل الخروج والدخول. البرنامج يعمل بدونها، و<kbd>Super</kbd>+<kbd>V</kbd> يفتح النافذة.
</details>

<details>
<summary><b><kbd>Super</kbd>+<kbd>V</kbd> لا يفتح شيئاً</b></summary>

<br>

قد يكون تطبيق آخر يحجز الاختصار (GNOME يستخدمه للإشعارات). ClipDeck ينبّهك عندما يتعذّر عليه حجز مفتاح؛ اختر غيره من الإعدادات ← الاختصارات. وفي Wayland اربط `clipdeck --toggle` من إعدادات سطح المكتب.
</details>

<details>
<summary><b>رسالة “Could not load the Qt platform plugin xcb”</b></summary>

<br>

ثبّت `libxcb-cursor`: ‏`sudo apt install libxcb-cursor0` · ‏`sudo dnf install xcb-util-cursor` · ‏`sudo pacman -S xcb-util-cursor`.
</details>

<details>
<summary><b>الاختيار ينسخ لكنه لا يلصق</b></summary>

<br>

في X11 ثبّت `libXtst` (‏`libxtst6` في Debian/Ubuntu). وفي مُركِّبات wlroots ثبّت `wtype`. أما GNOME وKDE على Wayland فلا يسمحان بمحاكاة الضغطات، فالصق بنفسك بـ <kbd>Ctrl</kbd>+<kbd>V</kbd>.
</details>

<details>
<summary><b>هل البرنامج يعمل؟</b></summary>

<br>

```bash
clipdeck --status
systemctl --user status clipdeck.service
journalctl --user -u clipdeck.service -n 50
```
</details>

---

## الإزالة

```bash
bash ~/.local/share/clipdeck/source/uninstall.sh            # يحتفظ بالسجل
bash ~/.local/share/clipdeck/source/uninstall.sh --purge    # يحذف السجل والإعدادات أيضاً
```

ومن نسخة المستودع استخدم `./uninstall.sh`.

---

## التطوير

```bash
git clone https://github.com/dayahimour/clipdeck.git && cd clipdeck
make dev            # التشغيل من ./src مباشرة
make test           # الاختبارات دون واجهة
make install-dev    # مشغّل يعمل من ./src (التعديلات فورية)
make screenshots    # إعادة توليد لقطات الشاشة
make icons          # إعادة رسم أيقونات PNG من ملف SVG
```

Python 3.10+ وPyQt6 وSQLite وربط `ctypes` مع `libX11` و`libXtst`، دون أي اعتماديات أخرى وقت التشغيل. ابدأ من [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)، والتغييرات في [docs/CHANGELOG.md](docs/CHANGELOG.md)، والخطط في [docs/ROADMAP.md](docs/ROADMAP.md).

المساهمات مرحّب بها، راجع [CONTRIBUTING.md](CONTRIBUTING.md)، وافتح issue قبل التغييرات الكبيرة.

## شكر

قواعد تنظيف الروابط منقولة من [منظّف الروابط](https://dayahimour.org/ar/link-cleaner/) في dayahimour.org. شعارات المنصات من [Simple Icons](https://simpleicons.org) (CC0).

## المطوّر

طوّره **Daya Himour**. تابع التحديثات والإصدارات الجديدة وأدوات أخرى على X: [@DayaHimour](https://x.com/DayaHimour)، أو زُر [dayahimour.org](https://dayahimour.org/ar/).

## الرخصة

[MIT](LICENSE) © ClipDeck contributors

</div>
