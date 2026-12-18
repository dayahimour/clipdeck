<div dir="rtl">

<p align="center">
  <img src="assets/clipdeck.svg" alt="شعار ClipDeck" width="96" height="96">
</p>

<h1 align="center">ClipDeck</h1>

<p align="center">
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/dayahimour/clipdeck/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml"><img alt="Linux distros" src="https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml/badge.svg"></a>
  <a href="https://github.com/dayahimour/clipdeck/releases/latest"><img alt="آخر إصدار" src="https://img.shields.io/github/v/release/dayahimour/clipdeck?color=F0764F&label=release"></a>
  <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/license-MIT-2B2A27"></a>
  <img alt="Pure Rust" src="https://img.shields.io/badge/rust-pure%20native%20%C2%B7%206.4%20MB-F0764F">
  <img alt="Linux, Windows, macOS" src="https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-2B2A27">
  <a href="https://x.com/DayaHimour"><img alt="Follow @DayaHimour on X" src="https://img.shields.io/badge/follow-%40DayaHimour-2B2A27?logo=x&logoColor=white"></a>
</p>

<p align="center">
  <b>سجل حافظة فائق الخفّة وخاص لأنظمة لينكس وويندوز وماك، مبني بلغة Rust النقية دون أي مكتبات رسوميات أو GPU.</b><br>
  نصوص وصور، تثبيت، بحث فوري بـ AVX2 — وكل رابط تنسخه يُنظَّف من التتبّع دون اتصال بالإنترنت.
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

### لينكس (أي توزيعة — x86_64 و ARM64، glibc و musl)

أمر واحد، دون `sudo`، يثبّت ملفاً تنفيذياً وحيداً ومستقلاً بحجم **6.4 ميجابايت** لمستخدمك فقط (يحمّل النسخة الجاهزة مع التحقق بـ `SHA-256` تلقائياً، أو يبني من المصدر):

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash
```

### ويندوز 10 / 11 (x86_64 و ARM64 — دون صلاحيات مدير)

```powershell
irm https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.ps1 | iex
```

### ماك (Apple Silicon و Intel)

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.sh | bash
```

أو حمّل حزمة **`ClipDeck.app`** الجاهزة (أو النسخ التنفيذية لجميع المنصات الثماني) من [صفحة الإصدارات](https://github.com/dayahimour/clipdeck/releases).

بعد التثبيت اضغط <kbd>Super</kbd>+<kbd>V</kbd> في **لينكس**، أو <kbd>Alt</kbd>+<kbd>V</kbd> في **ويندوز**، أو <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> في **ماك**. ويعمل ClipDeck تلقائياً مع كل جلسة.

<details>
<summary><b>ماذا يفعل المثبّت؟</b></summary>

<br>

1. يبني (أو يثبّت) ملف `clipdeck` التنفيذي المستقل بلغة Rust — دون Qt، ودون Python، ودون GTK، ودون أي مكتبات GPU (لا يرتبط إلا بـ `libc` و`libm` و`libgcc_s`).
2. يثبّت الأمر `clipdeck` في `~/.local/bin` مع أيقونات التطبيق ومدخل قائمة التطبيقات.
3. يحافظ بالكامل على سجلك وإعداداتك السابقة من الإصدار v1.2 (`~/.local/share/clipdeck/history.db` و`~/.config/clipdeck/settings.json`) وينظّف بيئة Python القديمة تلقائياً.
4. يفعّل التشغيل عند الدخول (خدمة `systemd --user` أو XDG autostart).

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

مع كل تعديل وكل أسبوع، يُثبَّت ملف ClipDeck 2.0 المستقل (نسخة glibc ونسخة musl الساكنة) داخل حاويات جديدة من 17 توزيعة لينكس **دون تثبيت أي مكتبة Qt أو GTK أو OpenGL**، ثم يُختبَر على شاشة X11 افتراضية: نسخ نص عربي وإنجليزي، وتنظيف رابط تتبّع، والتقاط صورة PNG، وفتح وإغلاق البطاقة بـ <kbd>Super</kbd>+<kbd>V</kbd>، والتحقق من خيط واحد و`0` نبضات معالج في الخمول، ثم إغلاق نظيف. [آخر النتائج](https://github.com/dayahimour/clipdeck/actions/workflows/distros.yml).

| العائلة | مُختبَرة | على الأساس نفسه (مشمولة) |
| --- | --- | --- |
| Debian / Ubuntu | Ubuntu 22.04 · 24.04 · الأحدث، Debian 12 · 13، Linux Mint 22، **Kali** (مستخدم عادي وroot) | Pop!_OS وZorin وelementary وMX وParrot… |
| Fedora / RHEL | Fedora وAlmaLinux 9 · 10 | Rocky وCentOS Stream وNobara… |
| Arch | Arch Linux وManjaro | EndeavourOS وGaruda وCachyOS… |
| openSUSE | Tumbleweed وLeap 16.0 | |
| Alpine (musl) | Alpine — ملف musl ساكن مستقل | |
| Void | Void Linux | |

</details>

**التحديث:** أعد تشغيل أمر التثبيت نفسه. **الإزالة:** انظر [في الأسفل](#الإزالة).

---

## لماذا ClipDeck؟

بدأ ClipDeck من إزعاج يومي على لينكس: تنسخ شيئاً، ثم تنسخ غيره، فيضيع الأول — النص الذي نسخته قبل ساعة، لقطة الشاشة من الأمس، الأمر الذي احتجته مرة أخرى. أسطح مكتب لينكس لا تحتفظ إلا بآخر عنصر في الحافظة، والبرامج الموجودة بدت قديمة أو ثقيلة أو تفسد عرض العربية. ClipDeck يحتفظ بكل ما تنسخه، على بُعد اختصار واحد، دون أن يزعجك.

ثم جاء منظّف الروابط. مشاركة المنشورات من X كانت تعني أن كل رابط يحمل `?s=20&t=…`، ويوتيوب يضيف `?si=`، وإنستغرام `?igsh=`. كانت هناك [أداة ويب](https://dayahimour.org/ar/link-cleaner/) لهذا الغرض أصلاً — وبما أن ClipDeck يرى كل ما تنسخه، صار ينظّف الروابط قبل أن تلصقها.

وفي الإصدار **v2.0** أُعيد بناء ClipDeck بالكامل من الصفر بلغة **Rust النقية** وبمحرك رسم مباشر إلى الذاكرة المشتركة بدون GPU ومشترك بين **لينكس (X11/Wayland)** و**ويندوز (Win32)** و**ماك (AppKit)**: نحو **2.0 ميجابايت** ذاكرة خاصة (`USS`) و**940 كيلوبايت** كومة ذاكرة في الخمول، **خيط نظام واحد**، **0.0% معالج في الخمول**، بحث عربي بـ AVX2 خلال **~14 ميكروثانية**، رسم مزدوج الذاكرة بلا ارتعاش (**~489 إطار/ثانية**)، دعم كامل لتخطيطات لوحة المفاتيح العربية والفرنسية (`XKB`/`IME`)، مؤشرات فأرة أصلية، صور مصغّرة في شريط النظام، ومعاينة عائمة فورية للنصوص الطويلة والصور.

<p align="center">
  <img src="assets/readme/hero.png" alt="ClipDeck 2.0" width="100%">
</p>

---

## المميزات

### تجد أي شيء في ميكروثانية

اضغط <kbd>Super</kbd>+<kbd>V</kbd>، اكتب بضعة أحرف (بالعربية أو الإنجليزية — مع تطبيع تلقائي للهمزات `أ/إ/آ→ا` و`ة→ه` و`ى→ي` وبلا أي تأخير)، ثم <kbd>Enter</kbd>: يُلصق العنصر مباشرة في النافذة التي كنت تعمل فيها، وفي الطرفية يُرسل <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> تلقائياً. اضغط مطولاً على <kbd>Ctrl</kbd> لتظهر الأرقام، واختر أياً من أول تسعة عناصر بـ <kbd>Ctrl</kbd>+<kbd>1</kbd>–<kbd>9</kbd>.

### روابط بلا تتبّع

انسخ رابطاً من يوتيوب أو X أو إنستغرام أو تيك توك، فيختفي معرّف المشاركة قبل أن تلصقه. [التفاصيل في الأسفل.](#تنظيف-الروابط)

### يفهم كل ما تنسخه

الروابط تُعرض بشعار منصتها، والأكواد بخط ثابت العرض، والألوان بمعاينة حية، ويتعرّف على البريد ولقطات الشاشة. السجل مقسّم إلى **المثبّتة · اليوم · أمس · هذا الأسبوع · أقدم**، مع الوقت الدقيق ومعاينة كاملة للنصوص الطويلة والصور.

### ثبّت المهم

العناصر المثبّتة تبقى في الأعلى ولا تُحذف تلقائياً أبداً: الأوامر، العناوين، القوالب، وكل ما تلصقه يومياً.

### عدّل أي شيء في مكانه

صحّح خطأً في أمر محفوظ، أو اختصر سجلاً طويلاً، أو عدّل مقطع كود قبل لصقه من جديد: افتح المعاينة واضغط **تعديل** (<kbd>Ctrl</kbd>+<kbd>E</kbd>). يدعم الالتفاف الناعم للأسطر وحفظ نهايات `CRLF` وإمكانية التراجع **Undo** لخمس ثوانٍ.

### متسامح مع الأخطاء

عند الحذف أو التعديل يظهر زر **تراجع** لخمس ثوانٍ، ومسح السجل يطلب تأكيداً دائماً. وكل الإجراءات متاحة بالزر الأيمن.

### يبدو أصيلاً — بلا ثقل GPU

مظهر داكن (**Graphite**) أو فاتح (**Paper**) أو حسب النظام. واجهة عربية حقيقية (من اليمين لليسار مع تشكيل كامل لثنائية الاتجاه) وإنجليزية. حركة نابضية فيزيائية متكيفة مع تردد شاشتك الدقيق (`60 Hz`، `120 Hz`، `144 Hz`، `240 Hz`) وظل غاوسي تحليلي بـ AVX2 — دون أي استهلاك لذاكرة Mesa أو OpenGL.

### خفيف كالريشة (قياس حيّ حقيقي)

قيس فعلياً على لينكس x86_64 (`clipdeck.service` يعمل بـ 146 عنصراً حقيقياً، ومع اختبار `clipdeck --bench` على 2,000 عنصر عربي وإنجليزي):

| المقياس | v1.2 (Python + PyQt6) | v2.0 (Rust نقي) |
| --- | --- | --- |
| **حجم التثبيت** | ~241 ميجابايت (venv + Qt6) | **6.4 ميجابايت** ملف واحد مستقل |
| **الذاكرة الخاصة في الخمول (`USS`)** | ~85–120 ميجابايت | **2.0 ميجابايت** (`4.2 MB` RSS · `940 KB` heap) |
| **عدد خيوط النظام (Threads)** | 12+ (Qt + OpenGL/Mesa) | **1** (`epoll_wait(..., -1)`) |
| **استهلاك المعالج في الخمول** | مؤقّتات دورية | **0.0% معالج · 0 إيقاظات/ثانية** |
| **المكتبات المشتركة (`ldd`)** | Qt6 وXCB وMesa وPython … | **`libc` و`libm` و`libgcc_s` فقط** |
| **البحث العربي والإنجليزي (2,000 عنصر)** | ~15–40 مللي ثانية | **14–18 ميكروثانية** (AVX2 Bloom) |
| **تنظيف الروابط** | ~50 ميكروثانية (Regex) | **1.85 ميكروثانية** (خطي بلا Regex) |
| **رسم إطار الواجهة الكامل** | GPU / مُركِّب | **~2.0 مللي ثانية (~489 FPS)** بالمعالج فقط |

شغّل `clipdeck --bench` في أي وقت لقياس الأداء على جهازك مباشرة.

<p align="center">
  <img src="assets/screenshots/popup-dark.png" width="49%" alt="المظهر الداكن">
  <img src="assets/screenshots/popup-light.png" width="49%" alt="المظهر الفاتح">
</p>

---

## تنظيف الروابط

<p align="center">
  <img src="assets/readme/demo.gif" alt="رابط يوتيوب مع معرّف تتبّع يُنسخ فيُحفظ نظيفاً" width="88%">
</p>

أزرار المشاركة تضيف معرّفاً إلى الرابط: `?si=` في يوتيوب وسبوتيفاي، و`?igsh=` في إنستغرام، و`s=20&t=…` في X. ClipDeck يحذفه **على جهازك لحظة النسخ** خلال ~1.9 ميكروثانية بخوارزمية خطية بدون تعابير نمطية (`Regex`)، ويُبقي كل ما يغيّر ما يُفتح.

| | يُحذف | يبقى |
| --- | --- | --- |
| **YouTube** | `si` و`feature` و`pp` | `v` و`t` (الوقت) و`list` و`index` |
| **X / Twitter** | كل الذيل في المنشورات والحسابات؛ و`s` و`t` و`ref_src` في غيرها | كلمات البحث |
| **Instagram** | كل الذيل في المنشورات والريلز والقصص والحسابات | `img_index` (شريحة المعرض) |
| **TikTok** | `is_from_webapp` و`sender_device` ومعرّفات المشاركة | الفيديو |
| **Facebook** | `mibextid` و`__cft__` و`__tn__` و`ref` | المنشور |
| **Threads · LinkedIn · Reddit · Spotify** | معرّفات المشاركة والتتبّع الخاصة بكل منصة | المحتوى |
| **أي موقع آخر** | `utm_*` و`fbclid` و`gclid` و`msclkid` و`mc_eid` … | النطاق والمسار والمعاملات الحقيقية و`#المرساة` |

- **فكّ روابط التحويل دون إنترنت:** `google.com/url?q=…` و`l.facebook.com/l.php?u=…` و`youtube.com/redirect` وروابط LinkedIn وReddit وغيرها.
- **حافظتك تحمل الرابط النظيف:** يحدث هذا فقط عند نسخ *رابط واحد*؛ لا يُعدَّل أي نص حر أبداً.
- **الرابط الأصلي على بُعد نقرة:** «نسخ الرابط الأصلي» من القائمة اليمنى أو المعاينة.
- **دمج المكرر:** الفيديو نفسه إن شوركَ مرتين بمعرّفين مختلفين يبقى عنصراً واحداً.
- **الروابط المختصرة لا تُفتح أبداً:** ClipDeck لا يجري أي اتصال بالشبكة.

<p align="center">
  <img src="assets/screenshots/preview-link-dark.png" width="49%" alt="معاينة تنظيف الرابط — داكن">
  <img src="assets/screenshots/preview-link-light.png" width="49%" alt="معاينة تنظيف الرابط — فاتح">
</p>

---

## الاختصارات

كل الاختصارات قابلة للتغيير من **الإعدادات ← الاختصارات** بالنقر ثم الضغط. وهي مرتبطة بالمفتاح الفعلي، فتعمل بسلاسة عند التبديل بين لوحة المفاتيح العربية والإنجليزية.

| الإجراء | لينكس | ويندوز | ماك |
| --- | --- | --- | --- |
| إظهار / إخفاء ClipDeck *(عام)* | <kbd>Super</kbd>+<kbd>V</kbd> | <kbd>Alt</kbd>+<kbd>V</kbd> | <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> |
| إيقاف / استئناف التسجيل *(عام)* | <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> |
| لصق العنصر المحدد | <kbd>Enter</kbd> · نقرة | <kbd>Enter</kbd> · نقرة | <kbd>Enter</kbd> · نقرة |
| نسخ دون لصق | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+نقرة | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+نقرة | <kbd>Shift</kbd>+<kbd>Enter</kbd> · <kbd>Shift</kbd>+نقرة |
| اختيار سريع | <kbd>Ctrl</kbd>/<kbd>Alt</kbd>+<kbd>1</kbd>–<kbd>9</kbd> | <kbd>Ctrl</kbd>/<kbd>Alt</kbd>+<kbd>1</kbd>–<kbd>9</kbd> | <kbd>Cmd</kbd>/<kbd>Ctrl</kbd>/<kbd>Opt</kbd>+<kbd>1</kbd>–<kbd>9</kbd> |
| التنقل | <kbd>↑</kbd> <kbd>↓</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> <kbd>Home</kbd> <kbd>End</kbd> | نفسه | نفسه |
| الفلتر التالي / السابق | <kbd>Tab</kbd> · <kbd>Shift</kbd>+<kbd>Tab</kbd> | نفسه | نفسه |
| تثبيت / إلغاء التثبيت | <kbd>Ctrl</kbd>+<kbd>P</kbd> | <kbd>Ctrl</kbd>+<kbd>P</kbd> | <kbd>Cmd</kbd>+<kbd>P</kbd> |
| معاينة | <kbd>Ctrl</kbd>+<kbd>O</kbd> | <kbd>Ctrl</kbd>+<kbd>O</kbd> | <kbd>Cmd</kbd>+<kbd>O</kbd> |
| تعديل النص *(داخل المعاينة)* · حفظ | <kbd>Ctrl</kbd>+<kbd>E</kbd> · <kbd>Ctrl</kbd>+<kbd>S</kbd> | <kbd>Ctrl</kbd>+<kbd>E</kbd> · <kbd>Ctrl</kbd>+<kbd>S</kbd> | <kbd>Cmd</kbd>+<kbd>E</kbd> · <kbd>Cmd</kbd>+<kbd>S</kbd> |
| حذف (مع التراجع) | <kbd>Delete</kbd> | <kbd>Delete</kbd> | <kbd>Delete</kbd> |
| مسح غير المثبّت | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> | <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>Delete</kbd> |
| الإعدادات | <kbd>Ctrl</kbd>+<kbd>,</kbd> | <kbd>Ctrl</kbd>+<kbd>,</kbd> | <kbd>Cmd</kbd>+<kbd>,</kbd> |
| مسح البحث · إغلاق | <kbd>Esc</kbd> | <kbd>Esc</kbd> | <kbd>Esc</kbd> |

## أوامر الطرفية

```bash
clipdeck                 # فتح النافذة (ويشغّل البرنامج إن لم يكن يعمل)
clipdeck --background    # التشغيل في اللوحة دون فتح النافذة
clipdeck --toggle        # إظهار / إخفاء — اربطه بمفتاح في Wayland
clipdeck --pause         # إيقاف / استئناف التسجيل
clipdeck --settings      # فتح الإعدادات
clipdeck --status        # عرض الحالة والجلسة والتردد وعدد العناصر
clipdeck --bench         # تشغيل اختبارات الأداء والذاكرة على جهازك
clipdeck --quit          # الإيقاف النظيف
```

---

## الخصوصية والأمان

- **محلي بالكامل.** لا اتصال بالشبكة، ولا قياس استخدام، ولا حسابات. السجل قاعدة SQLite WAL (`secure_delete = ON`) في `~/.local/share/clipdeck`، والإعدادات ملف JSON ذرّي في `~/.config/clipdeck`.
- **خاص افتراضياً.** المجلدان بصلاحية `0700` والملفات `0600` مع رفض الروابط الرمزية (`O_NOFOLLOW`)، ومقبس التحكم يتحقق من هوية المستخدم عبر `SO_PEERCRED`.
- **كلمات المرور لا تُحفظ.** ما يُعلّمه مدير كلمات المرور كسرّي (KeePassXC وKDE Wallet وBitwarden و1Password) يُتجاهل قبل حتى قراءة بياناته.
- **الروابط بلا تتبّع** محلياً ودون فتحها أبداً.
- **أوقف التسجيل متى شئت** من النافذة أو أيقونة اللوحة أو <kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd>.

<p align="center">
  <img src="assets/screenshots/settings-privacy.png" width="49%" alt="الإعدادات — الخصوصية والتخزين">
  <img src="assets/screenshots/settings-general.png" width="49%" alt="الإعدادات — عام">
</p>

---

## دعم المنصات وأسطح المكتب

| | لينكس X11 | لينكس Wayland (KDE وSway وHyprland) | لينكس Wayland (GNOME) | ويندوز 10 / 11 (x64 و ARM64) | ماك (Apple Silicon و Intel) |
| --- | :---: | :---: | :---: | :---: | :---: |
| **التقاط النصوص والصور** | ✓ `XFixes` + `ICCCM`/`INCR` | ✓ `ext-data-control` / `zwlr-data-control` | عبر XWayland (`DISPLAY`) | ✓ `WM_CLIPBOARDUPDATE` (`PNG` + `CF_DIB`) | ✓ `NSPasteboard` (`public.png` / `utf8`) |
| **الاختصار العام** | ✓ مدمج (`XGrabKey`) | اربط `clipdeck --toggle` | اربط `clipdeck --toggle` | ✓ مدمج (`RegisterHotKey`) | ✓ مدمج (`RegisterEventHotKey`) |
| **اللصق التلقائي في النافذة السابقة** | ✓ مدمج (`XTest`) | ✓ اختياري `wtype` (wlroots) | نسخ فقط | ✓ مدمج (`SendInput`) | ✓ `CGEventPost` *(يتطلب صلاحية Accessibility)* |
| **أيقونة الشريط / القائمة** | ✓ D-Bus SNI + `dbusmenu` v3 (بصور مصغّرة) | ✓ D-Bus SNI + `dbusmenu` v3 (بصور مصغّرة) | مع إضافة AppIndicator | ✓ Win32 `Shell_NotifyIconW` | ✓ `NSStatusBar` + `NSMenu` (بصور مصغّرة) |
| **التشغيل عند الدخول** | `systemd --user` / XDG | `systemd --user` / XDG | `systemd --user` / XDG | `HKCU\...\Run` | `LaunchAgents` `.plist` |

> **ملاحظات المنصات:**
> - **ويندوز:** الاختصار الافتراضي هو <kbd>Alt</kbd>+<kbd>V</kbd> لأن ويندوز يحجز <kbd>Win</kbd>+<kbd>V</kbd> لسجل الحافظة المدمج بالنظام.
> - **ماك:** النسخ يعمل فوراً؛ ولتفعيل اللصق التلقائي في التطبيقات الأخرى امنح ClipDeck صلاحية الوصول من **إعدادات النظام ← الخصوصية والأمان ← إمكانية الوصول (Accessibility)**.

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

كل شيء متاح من نافذة الإعدادات، والملف هو `~/.config/clipdeck/settings.json` (متوافق 100% مع v1.x).

<details>
<summary><b>كل الخيارات</b></summary>

<br>

| المفتاح | الافتراضي | |
| --- | --- | --- |
| `language` | لغة النظام | `"en"` أو `"ar"` |
| `theme` | `"system"` | `"system"` أو `"dark"` أو `"light"` |
| `auto_paste` | `true` | اللصق في النافذة السابقة عند الاختيار |
| `popup_position` | `"cursor"` | `"cursor"` أو `"center"` أو `"top_center"` |
| `max_history_items` | `250` | من 20 إلى 5000، والمثبّتة لا تُحسب |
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

قد يكون تطبيق آخر يحجز الاختصار (GNOME يستخدمه للإشعارات). اختر اختصاراً آخر من **الإعدادات ← الاختصارات**. وفي Wayland اربط `clipdeck --toggle` من إعدادات سطح المكتب.
</details>

<details>
<summary><b>الاختيار ينسخ لكنه لا يلصق على Wayland</b></summary>

<br>

في X11 اللصق التلقائي مدمج مباشرة داخل ClipDeck (دون أي مكتبات إضافية). وفي مُركِّبات wlroots (Sway وHyprland) ثبّت `wtype`. أما GNOME وKDE على Wayland فلا يسمحان بمحاكاة الضغطات، فالصق بنفسك بـ <kbd>Ctrl</kbd>+<kbd>V</kbd>.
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

**لينكس وماك:**

```bash
curl -fsSL https://raw.githubusercontent.com/dayahimour/clipdeck/main/uninstall.sh | bash
# أو من نسخة المستودع (أضف --purge لحذف السجل والإعدادات أيضاً):
./uninstall.sh
./uninstall.sh --purge
```

**ويندوز (PowerShell):**

```powershell
irm https://raw.githubusercontent.com/dayahimour/clipdeck/main/uninstall.ps1 | iex
# أو من نسخة المستودع (أضف -Purge لحذف السجل والإعدادات أيضاً):
.\uninstall.ps1 -Purge
```

---

## التطوير

```bash
git clone https://github.com/dayahimour/clipdeck.git && cd clipdeck
make test           # تشغيل اختبارات Rust
make build          # بناء النسخة المُحسَّنة (target/release/clipdeck)
make bench          # اختبارات الأداء والبحث والذاكرة الحيّة
make dev            # البناء والتشغيل المباشر
make install-dev    # ربط ~/.local/bin/clipdeck بـ ./target/release/clipdeck
make screenshots    # إعادة توليد لقطات README الإنجليزية بمحرك Rust
make icons          # إعادة رسم أيقونات PNG و SVG بمحرك Rust
```

مبني بـ Rust النقي (إصدار 2021) وSQLite مدمجة (`rusqlite`) وX11 نقي (`x11rb`) وWayland نقي (`wayland-client`) وتشكيل نصوص (`rustybuzz` + `unicode-bidi` + `swash`) وتصيير SVG (`resvg`/`tiny-skia`). ابدأ من [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)، والتغييرات في [docs/CHANGELOG.md](docs/CHANGELOG.md)، والخطط في [docs/ROADMAP.md](docs/ROADMAP.md).

المساهمات مرحّب بها، راجع [CONTRIBUTING.md](CONTRIBUTING.md)، وافتح issue قبل التغييرات الكبيرة.

## شكر

قواعد تنظيف الروابط منقولة من [منظّف الروابط](https://dayahimour.org/ar/link-cleaner/) في dayahimour.org. شعارات المنصات من [Simple Icons](https://simpleicons.org) (CC0).

## المطوّر

طوّره **Daya Himour**. تابع التحديثات والإصدارات الجديدة وأدوات أخرى على X: [@DayaHimour](https://x.com/DayaHimour)، أو زُر [dayahimour.org](https://dayahimour.org/ar/).

## الرخصة

[MIT](LICENSE) © ClipDeck contributors

</div>
