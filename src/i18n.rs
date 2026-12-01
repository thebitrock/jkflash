//! UI language (English / Ukrainian) and the in-app flashing guide.
//! UI strings are written as (en, uk) pairs at the call site through `Lang::t`.
//! Messages from lib.rs stay English; `lead` puts a localized first sentence in front of the
//! ones the user has to act on.

#[derive(Clone, Copy, PartialEq)]
pub enum Lang { En, Uk }

impl Lang {
    /// From LC_ALL / LC_MESSAGES / LANG (Unix); English elsewhere or when unset.
    pub fn from_env() -> Self {
        for v in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(s) = std::env::var(v) && !s.is_empty() {
                return if s.starts_with("uk") { Lang::Uk } else { Lang::En };
            }
        }
        Lang::En
    }

    pub fn t(self, en: &'static str, uk: &'static str) -> &'static str {
        match self { Lang::En => en, Lang::Uk => uk }
    }

    pub fn name(self) -> &'static str {
        match self { Lang::En => "English", Lang::Uk => "Українська" }
    }

    /// A localized lead sentence for a lib.rs error the user must act on (None = show as is).
    pub fn lead(self, msg: &str) -> Option<&'static str> {
        if self == Lang::En { return None }
        Some(if msg.contains("not one of the official files") {
            "Файл не є офіційним образом прошивки."
        } else if msg.contains("pack current") {
            "Через батарею тече струм: від'єднайте навантаження і зарядний пристрій."
        } else if msg.contains("for a backup") {
            "Не вдалося зчитати налаштування для резервної копії, тому прошивку не розпочато."
        } else if msg.starts_with("refusing:") {
            "Ця прошивка не підходить до пристрою."
        } else if msg.starts_with("no answer from the BMS application") {
            "БМС не відповідає. Перевірте кабель і адресу; якщо плата вже в завантажувачі, див. «Розширені»."
        } else if msg.contains("without a complete application") {
            "Не вимикайте живлення плати. Вона може бути в завантажувачі без повної програми: прошийте той самий файл ще раз (якщо плата не відповідає — з винятком «Пристрій не відповідає»)."
        } else if msg.starts_with("cancelled") {
            "Оновлення скасовано."
        } else {
            return None;
        })
    }
}

pub enum Block {
    /// A sub-heading inside a step.
    Sub(&'static str),
    Bullet(&'static str),
}

/// One numbered guide step; the number matches the form section with the same index + 1.
pub struct Section {
    pub title: &'static str,
    pub body: &'static [Block],
}

use Block::*;

/// The flashing guide: a warning, then five steps that match the form's numbered sections.
/// Sources: the vendor firmware page and documents on jkbms.net (downloads/firmware, as of 2026-11-30)
/// (INVENTORY.md section 5), rewritten for this tool, plus the checks lib.rs enforces.
pub fn guide(l: Lang) -> (&'static str, &'static [Section; 5]) {
    match l {
        Lang::En => ("This tool has not been verified on a real device yet. Practise on a spare board you can afford to lose, never on a battery you depend on.", &GUIDE_EN),
        Lang::Uk => ("Цю програму ще не перевірено на реальному пристрої. Тренуйтеся на запасній платі, яку не шкода втратити, і ніколи — на батареї, від якої ви залежите.", &GUIDE_UK),
    }
}

const GUIDE_EN: [Section; 5] = [
    Section { title: "Choose the firmware file", body: &[
        Bullet("Choose the .jkbms file with Browse… or drop it onto the window. Only JK-PB series boards support this update."),
        Bullet("The model in the file must equal the model of the board exactly, for example JK-PB2A16S20P."),
        Bullet("V15 and V19 are different hardware families. Never flash V19 on factory V15 hardware or V15 on V19 hardware: wrong firmware can make the BMS unusable. Check the hardware revision printed on the BMS, because the same model name is used on several revisions. No V24 firmware is published."),
        Bullet("The file must be marked \"Official image\": byte-identical to one of the 17 official images (V15.42, V19.31, V19.36). A corrupt or modified file can leave the board without a working application. An unknown file needs an override in Advanced."),
    ]},
    Section { title: "Connect and read the device", body: &[
        Sub("You need"),
        Bullet("A USB–RS485 adapter. Tested design: FTDI FT2232 (channel A is used and is selected automatically). Other adapters are not tested."),
        Bullet("A cable from the adapter to the RJ45 socket of the BMS. The socket is RJ45-shaped but is not Ethernet: never plug it into a computer network port."),
        Bullet("Power: connect only the battery total positive and negative (B+ and B−). Balance leads and temperature probes may stay disconnected."),
        Sub("Port and wiring"),
        Bullet("The vendor firmware page and the PC software manual say RS485-1: of the two rightmost RJ45 sockets on the communication board, the left one."),
        Bullet("The board specification instead names RS485-2 for PC and parallel communication (115200 baud). The vendor documents conflict, and this tool has not been tried on either port yet. Start with RS485-1."),
        Bullet("RJ45 pinout of both RS485 sockets: pins 1 and 8 = B, pins 2 and 7 = A, pins 3 and 6 = GND, pins 4 and 5 not connected."),
        Sub("Address"),
        Bullet("Set DIP switch 1 to ON and switches 2, 3 and 4 to OFF. This is address 1; choose address 1 in this app."),
        Bullet("Do not connect a second BMS in parallel and do not use master/slave mode. Address 0 (parallel master) cannot be used here."),
        Sub("Read device"),
        Bullet("Click Read device. The app shows the model, hardware and firmware of the board and compares them with the file."),
        Bullet("Model, major version and hardware must match. This can never be overridden: firmware for another model or hardware generation can make the BMS unusable."),
        Bullet("Vendor rule: a newer minor version only (for example V19.20 → V19.36). The same or an older version needs an override in Advanced."),
        Bullet("If the board does not answer at all (for example it is already in the bootloader), tick \"The device does not answer\" in Advanced. The model is then NOT checked: you are responsible for matching the model sticker on the board with the file."),
    ]},
    Section { title: "Check the setup", body: &[
        Bullet("Only this one pack is on the RS485 bus: another BMS on the bus could answer instead or disturb the transfer."),
        Bullet("No load and no charger are connected: the BMS does not protect the pack while it is in the bootloader. The app also reads the pack current and refuses above 0.5 A, but that is a single reading; a charger or load can switch on later."),
        Bullet("Power will not be interrupted: if the B+/B− supply is lost during the transfer, the board is left without a complete application."),
        Bullet("The tool cannot check these three, so you tick them. They are cleared after every attempt."),
    ]},
    Section { title: "Flash", body: &[
        Bullet("Type the model name exactly as shown, then click Flash and confirm."),
        Bullet("The app checks the board once more, saves the current settings to a backup file next to the firmware file (the update resets all settings; without a backup it does not flash), sends the enter-bootloader command and transfers the firmware."),
        Bullet("The file is sent in 128-byte blocks; the window shows the count (804 blocks for 073-JK-PB2A16S20P V19.36). The data itself takes about 10 s at 115200 baud; the total time on a real board has not been measured yet."),
        Bullet("If the progress stays at \"Waiting for the bootloader\", use the vendor's forced-update sequence: press and hold the BMS power button, briefly press the blue-and-white reset button immediately left of the DIP switches, and keep holding the power button during the update. Release it only after the confirmation beep; the BMS then switches off, so press the power button again. The app waits up to 2 minutes for the bootloader."),
        Bullet("Do not close the window or unplug anything while blocks are being sent."),
        Bullet("The hourly 8-digit unlock code from the vendor site (Force Updating in JK-BMS-MONITOR) is not needed with this app."),
    ]},
    Section { title: "After the update, or if it fails", body: &[
        Sub("After the update"),
        Bullet("The app waits about 30 s and reads the version back. If the board does not answer, that is not necessarily a failure (the update resets settings); check the version with the vendor app."),
        Bullet("\"Cell Count is Not Equal to Settings\" and \"Temp Sensor Abnormal\" can appear until the settings are restored and the sensors are connected. Restore the settings from the backup file (its path is shown at the bottom of the window), check the version, and investigate any alarm that remains before using the battery."),
        Sub("If it fails"),
        Bullet("Do not switch the BMS off and do not unplug the adapter."),
        Bullet("The board may be left in the bootloader without a complete application. Flash the same file again; if the board no longer answers, use \"The device does not answer\" in Advanced and the button sequence if needed."),
        Bullet("Keep the transfer (TX/RX) log: it records every byte and is needed to find the cause. Its path is shown at the bottom of the window and in Details."),
    ]},
];

const GUIDE_UK: [Section; 5] = [
    Section { title: "Виберіть файл прошивки", body: &[
        Bullet("Виберіть файл .jkbms кнопкою «Огляд…» або перетягніть його у вікно. Це оновлення підтримують лише плати серії JK-PB."),
        Bullet("Модель у файлі має точно збігатися з моделлю плати, наприклад JK-PB2A16S20P."),
        Bullet("V15 і V19 — різні апаратні сімейства. Ніколи не прошивайте V19 на заводське залізо V15 або V15 на V19: невідповідна прошивка може зробити БМС непридатною. Перевірте апаратну ревізію, надруковану на БМС, бо однакова назва моделі буває на кількох ревізіях. Прошивку для V24 не опубліковано."),
        Bullet("Файл має бути позначений «Офіційний образ», тобто побайтно збігатися з одним із 17 офіційних образів (V15.42, V19.31, V19.36). Пошкоджений або змінений файл може залишити плату без робочої програми. Для невідомого файлу потрібен виняток у «Розширених»."),
    ]},
    Section { title: "Підключіть і зчитайте пристрій", body: &[
        Sub("Що потрібно"),
        Bullet("Перетворювач USB–RS485. Перевірена схема: FTDI FT2232 (використовується канал A, його вибрано автоматично). Інші перетворювачі не перевірялися."),
        Bullet("Кабель від перетворювача до гнізда RJ45 на БМС. Гніздо має форму RJ45, але це не Ethernet: ніколи не вмикайте його в мережевий порт комп'ютера."),
        Bullet("Живлення: підключіть лише загальний плюс і мінус батареї (B+ і B−). Балансувальні дроти й датчики температури можна не підключати."),
        Sub("Порт і підключення"),
        Bullet("Сторінка прошивок виробника та посібник до програми для ПК вказують RS485-1: з двох крайніх правих гнізд RJ45 на платі зв'язку — ліве."),
        Bullet("Специфікація плати натомість називає RS485-2 для зв'язку з ПК і паралельного з'єднання (115200 бод). Документи виробника суперечать одне одному, а цю програму ще не випробувано на жодному з портів. Почніть з RS485-1."),
        Bullet("Розпіновка RJ45 обох гнізд RS485: контакти 1 і 8 = B, 2 і 7 = A, 3 і 6 = GND, 4 і 5 не підключені."),
        Sub("Адреса"),
        Bullet("Перемикач 1 — ON, перемикачі 2, 3 і 4 — OFF. Це адреса 1; виберіть адресу 1 у програмі."),
        Bullet("Не підключайте другу БМС паралельно і не використовуйте режим ведучий/ведений. Адресу 0 (ведучий у паралелі) тут використати не можна."),
        Sub("Зчитування пристрою"),
        Bullet("Натисніть «Зчитати пристрій». Програма покаже модель, залізо і прошивку плати та порівняє їх із файлом."),
        Bullet("Модель, старша версія і залізо мають збігатися. Цю перевірку обійти не можна: прошивка для іншої моделі чи покоління заліза може зробити БМС непридатною."),
        Bullet("Правило виробника: лише новіша молодша версія (наприклад, V19.20 → V19.36). Для тієї самої або старішої версії потрібен виняток у «Розширених»."),
        Bullet("Якщо плата зовсім не відповідає (наприклад, вона вже в завантажувачі), позначте «Пристрій не відповідає» в «Розширених». Тоді модель НЕ перевіряється: ви самі відповідаєте за те, щоб наліпка з моделлю на платі збігалася з файлом."),
    ]},
    Section { title: "Перевірте підключення", body: &[
        Bullet("На шині RS485 лише цей один пакет: інша БМС на шині може відповісти замість потрібної або завадити передаванню."),
        Bullet("Навантаження і зарядний пристрій від'єднано: поки плата в завантажувачі, БМС не захищає батарею. Програма також зчитує струм батареї і відмовляє, якщо він більший за 0,5 А, але це одне вимірювання; зарядний пристрій чи навантаження можуть увімкнутися пізніше."),
        Bullet("Живлення не перерветься: якщо живлення B+/B− зникне під час передавання, плата залишиться без повної програми."),
        Bullet("Програма не може перевірити ці три пункти, тому їх позначаєте ви. Після кожної спроби позначки знімаються."),
    ]},
    Section { title: "Прошивання", body: &[
        Bullet("Введіть назву моделі точно так, як показано, натисніть «Прошити» і підтвердьте."),
        Bullet("Програма ще раз перевірить плату, збереже поточні налаштування в резервну копію поруч із файлом прошивки (оновлення скидає всі налаштування; без резервної копії прошивка не починається), надішле команду входу в завантажувач і передасть прошивку."),
        Bullet("Файл передається блоками по 128 байтів; вікно показує їх кількість (804 блоки для 073-JK-PB2A16S20P V19.36). Самі дані займають близько 10 с на 115200 бод; повний час на реальній платі ще не виміряно."),
        Bullet("Якщо прогрес зупинився на «Очікування завантажувача», виконайте примусове оновлення за інструкцією виробника: натисніть і утримуйте кнопку живлення БМС, коротко натисніть синьо-білу кнопку скидання одразу ліворуч від DIP-перемикачів і тримайте кнопку живлення під час оновлення. Відпустіть її лише після звукового сигналу; потім БМС вимкнеться — натисніть кнопку живлення ще раз. Програма чекає на завантажувач до 2 хвилин."),
        Bullet("Не закривайте вікно і нічого не від'єднуйте, поки передаються блоки."),
        Bullet("Щогодинний 8-цифровий код розблокування з сайту виробника (Force Updating у JK-BMS-MONITOR) у цій програмі не потрібен."),
    ]},
    Section { title: "Після оновлення або в разі помилки", body: &[
        Sub("Після оновлення"),
        Bullet("Програма чекає близько 30 с і зчитує версію назад. Якщо плата не відповідає, це не обов'язково помилка (оновлення скидає налаштування); перевірте версію в програмі виробника."),
        Bullet("Можуть з'явитися «Cell Count is Not Equal to Settings» і «Temp Sensor Abnormal», доки налаштування не відновлено, а датчики не підключено. Відновіть налаштування з резервної копії (шлях до неї показано внизу вікна), перевірте версію і з'ясуйте причину будь-якої тривоги, що лишилася, перш ніж користуватися батареєю."),
        Sub("Якщо сталася помилка"),
        Bullet("Не вимикайте БМС і не від'єднуйте перетворювач."),
        Bullet("Плата може залишитися в завантажувачі без повної програми. Прошийте той самий файл ще раз; якщо плата більше не відповідає — з винятком «Пристрій не відповідає» в «Розширених» і, за потреби, з послідовністю кнопок."),
        Bullet("Збережіть журнал передавання (TX/RX): він записує кожен байт і потрібен, щоб знайти причину. Його шлях показано внизу вікна і в «Подробицях»."),
    ]},
];
