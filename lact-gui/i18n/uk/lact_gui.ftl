info-page = Відомості про обладнання
oc-page = Розгін
thermals-page = Температура
software-page = Відомості про ПЗ
hardware-info = Відомості про обладнання
watt = Вт
system-section = Система
device-name = Назва пристрою
version = Версія
show-button = Показати
cache-instruction = Інструкції
cache-cpu = ЦП
auto-page = Автоматично
lact-daemon = Служба LACT
lact-gui = Інтерфейс LACT
kernel-version = Версія ядра
instance = Екземпляр
compute-units = Обчислювальні блоки
platform-name = Назва платформи
api-version = Версія API
driver-name = Назва драйвера
driver-version = Версія драйвера
cl-c-version = Версія OpenCL C
workgroup-size = Розмір робочої групи
global-memory = Глобальна пам'ять
local-memory = Локальна пам'ять
features = Можливості
extensions = Розширення
device-not-found = Пристрій { $kind } не знайдено
cache-info = Відомості про кеш
amd-cache-desc =
    Кеш L{ $level } ({ $types }), { $size }, { $shared ->
        [1] локальний для кожного CU
       *[other] спільний для { $shared } CU
    }
nvidia-cache-desc = { $size } L{ $level }
cache-data = Дані
monitoring-section = Моніторинг
temperatures = Температури
oc-missing-fan-control-warning = Увага: підтримку розгону вимкнено, керування вентиляторами недоступне.
fan-speed = Оберти вентиляторів
throttling = Тротлінг
curve-page = Крива
static-page = Фіксований
target-temp = Цільова температура
acoustic-limit = Ліміт обертів
acoustic-target = Цільові оберти
min-fan-speed = Мінімальні оберти
zero-rpm = Режим Zero RPM
zero-rpm-stop-temp = Температура зупинки вентиляторів
static-speed = Фіксовані оберти
reset-button = Скинути
pmfw-reset-warning = Увага: налаштування прошивки вентиляторів буде скинуто!
temperature-sensor = Датчик температури
spindown-delay = Затримка зниження обертів
spindown-delay-tooltip = Скільки часу температура ГП має залишатися нижчою, перш ніж почнеться зниження обертів вентиляторів
speed-change-threshold = Поріг зміни обертів
automatic-mode-threshold = Поріг автоматичного режиму
automatic-mode-threshold-tooltip =
    Перемикає керування вентиляторами в автоматичний режим, коли температура опускається нижче цього значення.

    Багато відеокарт Nvidia дають змогу зупиняти вентилятори лише в автоматичному режимі керування, а для користувацької кривої діапазон обертів обмежено, наприклад 30-100%.

    Цей параметр дає змогу обійти це обмеження: користувацька крива діє лише за температури, вищої за вказану, а за нижчої працює вбудований автоматичний режим відеокарти з підтримкою Zero RPM.
amd-oc = Розгін AMD
amd-oc-disabled = Розгін AMD не ввімкнено! <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">Деякі функції будуть недоступні.</a>
amd-oc-status =
    Розгін AMD наразі: <b>{ $status ->
        [true] Увімкнено
        [false] Вимкнено
       *[other] Невідомо
    }</b>
amd-oc-detected-system-config =
    Виявлена конфігурація системи: <b>{ $config ->
        [unsupported] Не підтримується
       *[other] { $config }
    }</b>
pcie-speed = Швидкість з'єднання PCIe
enable-amd-oc = Увімкнути розгін AMD
enable-amd-oc-description = Буде ввімкнено функцію overdrive драйвера amdgpu: LACT створить файл <b>{ $path }</b> та оновить initramfs. Ви справді хочете продовжити?
disable-amd-oc = Вимкнути розгін AMD
disable-amd-oc-description = Підтримку розгону AMD (overdrive) буде вимкнено після наступного перезавантаження.
reset-config = Скинути конфігурацію
reset-config-description = Усі налаштування ГП буде скинуто до типових значень, а всі профілі — безповоротно видалено
power-cap = Ліміт потужності
ghz = ГГц
mhz = МГц
mebibyte = МіБ
stats-section = Статистика
gpu-clock = Частота ядра ГП
gpu-clock-avg = Середня частота ядра ГП
gpu-clock-target = Цільова частота ядра ГП
gpu-voltage = Напруга ГП
gpu-temp = Температура
gpu-usage = Використання ГП
vram-clock = Частота відеопам'яті
power-usage = Енергоспоживання
no-throttling = Немає
unknown-throttling = Невідомо
missing-stat = Н/Д
performance-level-auto = Автоматично
performance-level-high = Максимальні частоти
performance-level-low = Мінімальні частоти
performance-level-manual = Вручну
performance-level-auto-description = Автоматично регулювати частоти ГП і відеопам'яті. (Типово)
performance-level-high-description = Завжди використовувати максимальні частоти ГП і відеопам'яті
performance-level-low-description = Завжди використовувати мінімальні частоти ГП і відеопам'яті
performance-level-manual-description = Ручне керування продуктивністю
power-profile-mode = Режим профілю живлення
manual-level-needed = Щоб використовувати P-States і режими живлення, встановіть рівень продуктивності «Вручну»
overclock-section = Частота й напруга
show-all-pstates = Усі P-States
pstate-list-description = <b>Наведені нижче значення — це зсуви частоти для кожного P-State, від найвищого до найнижчого.</b>
no-clocks-data = Дані про частоти недоступні
reset-oc-tooltip = Увага: усі налаштування частот буде скинуто до типових значень!
gpu-clock-offset = Зсув частоти
max-gpu-voltage = Максимальна напруга
min-gpu-voltage = Мінімальна напруга
gpu-voltage-offset = Зсув напруги
pstates = P-States
gpu-pstates = P-States ГП
vram-pstates = P-States відеопам'яті
pstates-manual-needed = Щоб увімкнути налаштування P-States, встановіть рівень продуктивності «Вручну».
enable-pstate-config = Налаштування P-States
settings-profile = Профіль налаштувань
auto-switch-profiles = Перемикати автоматично
add-profile = Додати новий профіль
import-profile = Імпортувати профіль із файлу
create-profile = Створити профіль
name = Назва
profile-copy-from = Скопіювати з профілю:
create = Створити
cancel = Скасувати
save = Зберегти
default-profile = Типовий
rename-profile = Перейменувати профіль
rename-profile-from = Перейменувати профіль <b>{ $old_name }</b> на:
delete-profile = Видалити профіль
edit-rules = Редагувати правила
edit-rule = Редагувати правило
remove-rule = Видалити правило
profile-rules = Правила профілю
export-to-file = Експортувати у файл
profile-activation = Активація
profile-hooks = Хуки
profile-activation-desc = Активувати профіль «{ $name }», коли:
any-rules-matched = Виконується будь-яке з наведених правил:
all-rules-matched = Виконуються всі наведені правила:
activation-settings-status =
    Вибрані умови активації наразі <b>{ $matched ->
        [true] виконуються
       *[false] не виконуються
    }</b>
activation-auto-switching-disabled = Автоматичне перемикання профілів наразі вимкнено
profile-hook-command = Виконати команду, коли профіль «{ $cmd }»:
profile-hook-activated = Активовано:
profile-hook-deactivated = Деактивовано:
profile-hook-note = Примітка: ці команди виконує служба LACT від імені root, і вони не мають доступу до стільничного середовища. Тому їх не можна використовувати безпосередньо для запуску графічних програм.
profile-rule-process-tab = Процес запущено
profile-rule-gamemode-tab = Gamemode активний
profile-rule-process-name = Назва процесу:
profile-rule-args-contain = Аргументи містять:
profile-rule-specific-process = З певним процесом:
amd-oc-description =
    { $config ->
        [rpm-ostree] Тут можна ввімкнути або вимкнути підтримку розгону AMD (overdrive): LACT задасть параметри завантаження через <b>rpm-ostree</b>.
        [unsupported]
            Поточну систему не розпізнано як таку, що підтримує автоматичне налаштування overdrive.
            Ви можете спробувати ввімкнути розгін через LACT, але, щоб зміни набули чинності, може знадобитися вручну перегенерувати initramfs.
            Якщо це не допоможе, можна додати <b>amdgpu.ppfeaturemask=0xffffffff</b> до параметрів завантаження у вашому завантажувачі.
       *[other] Тут можна ввімкнути або вимкнути підтримку розгону AMD (overdrive): LACT створить файл <b>{ $path }</b> та оновить initramfs.
    }

    Докладніше див. у <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">вікі</a>.
amd-oc-updating-configuration = Оновлення конфігурації (це може зайняти деякий час)
amd-oc-updating-done = Конфігурацію оновлено. Перезавантажте систему, щоб застосувати зміни.
plot-show-detailed-info = Показати докладні відомості
reconnecting-to-daemon = З'єднання зі службою втрачено, відновлення…
daemon-connection-lost = З'єднання втрачено
generate-debug-snapshot = Створити знімок для налагодження
dump-vbios = Зберегти дамп VBIOS
reset-all-config = Скинути всю конфігурацію
stats-update-interval = Інтервал оновлення (мс)
apply-button = Застосувати
revert-button = Скасувати зміни
vram-usage = Використання відеопам'яті:
performance-level = Рівень продуктивності
historical-data-title = Історія показників
graphs-per-row = Графіків у рядку:
time-period-seconds = Проміжок часу (секунди):
reset-all-graphs-tooltip = Скинути всі графіки
add-graph = Додати графік
delete-graph = Видалити графік
edit-graphs = Редагувати
export-csv = Експортувати в CSV
edit-graph-sensors = Редагувати датчики графіка
gibibyte = ГіБ
crash-page-title = Збій програми
exit = Вийти
bytes = Б
kibibyte = КіБ
hw-ip-info = Апаратні IP-блоки
hw-queues = черг.
theme = Тема
theme-auto = Автоматично
vf-curve-editor = Редактор кривої VF
nvidia-vf-curve-warning =
    Редактор кривої напруги та частоти використовує недокументовані можливості драйвера.
    <span weight = "heavy" underline = "single">Користуйтеся ним на власний ризик</span>.
voltage = Напруга
frequency = Частота
vf-active-curve = Активна крива
vf-base-curve = Базова крива
vf-curve-visible-range = Видимий діапазон (%):
vf-curve-visible-range-to = до
vf-curve-flatten-right = Вирівняти криву праворуч від точки
preferences = Налаштування
ui = Інтерфейс
daemon = Служба
about = Про програму
confirm = Підтвердити
confirm-settings = Підтвердити налаштування
settings-confirmation = Зберегти нові налаштування? (Повернення до попередніх через { $seconds_left } с)
error-heading = Помилка
daemon-info-heading = Відомості про службу
version-mismatch-description =
    Версії інтерфейсу та служби не збігаються ({ $gui_version }-{ $gui_commit } і { $daemon_version }-{ $daemon_commit })!
    Якщо ви оновили LACT, потрібно перезапустити службу.
close = Закрити
menu = Меню
displays-page = Відомості про дисплеї
display-title = Дисплей { $identifier }
display-manufacturer = Виробник
display-product-code = Код продукту
display-model = Модель
display-physical-size = Фізичний розмір
display-connection = Підключення
display-manufacture-date = Дата виготовлення
vf-curve-flatten-selection = Вирівняти виділене
displays-missing = Дисплеїв не виявлено
gtt-usage = Використання GTT:
color-scheme = Колірна схема
color-scheme-auto = Системна
color-scheme-light = Світла
color-scheme-dark = Темна
power-mizer-mode = Режим PowerMizer
power-mizer-mode-auto = Авто
power-mizer-mode-adaptive = Адаптивний
power-mizer-mode-prefer-maximum-performance = Максимальна продуктивність
power-mizer-mode-prefer-consistent-performance = Стабільна продуктивність
power-mizer-mode-auto-description = Дозволити драйверу обирати політику продуктивності.
power-mizer-mode-adaptive-description = Регулювати частоти ГП залежно від навантаження.
power-mizer-mode-prefer-maximum-performance-description = Надавати перевагу максимальній продуктивності в межах, дозволених драйвером.
power-mizer-mode-prefer-consistent-performance-description = Зафіксувати базові частоти ГП.
service-explanation =
    Для застосування налаштувань ГП потрібна системна служба LACT.
    Без неї LACT працює в автономному режимі, у якому доступні лише перегляд відомостей і моніторинг.
service-connection-status = Стан з'єднання
service-status = Стан служби
service-permission-denied =
    Доступ заборонено: налаштування служби не дозволяють з'єднання від імені вашого користувача.
    Докладніше див. на <a href="https://github.com/ilya-zlobintsev/lact#configuration">GitHub</a>
service-connected = з'єднано
service-version = Версія служби
service-version-mismatch = не збігається
service-logs = Журнали служби
service-start = Запустити
service-stop = Зупинити
service-restart = Перезапустити
service-disconnected = не з'єднано
gui-version = Версія інтерфейсу
gpu-voltage-boost = Voltage Boost
gpu-voltage-boost-tooltip = Визначає, яка частина додаткового запасу напруги, заданого драйвером, доступна. 100% означає весь цей запас, а не 100% загальної напруги ГП. Більший запас може допомогти утримувати вищі частоти, але збільшує енергоспоживання та нагрівання.
no-fan-detected = Вентиляторів не виявлено
no-sensors-found = Датчиків не знайдено
service-autostart = Автозапуск разом із системою
service-autostart-disable = Також вимкнути автозапуск
reset-now-button = Скинути зараз
default-button = Типово
service-setup-title = Налаштування служби
setup-error = Помилка налаштування: { $error }
extra-clocks = Інші частоти
performance-level-profile-standard = Профілювання: стандарт
performance-level-profile-min-sclk = Профілювання: мін. частота ГП
performance-level-profile-min-mclk = Профілювання: мін. частота відеопам'яті
performance-level-profile-peak = Профілювання: пік
performance-level-profile-standard-description = Фіксований режим профілювання
performance-level-profile-min-sclk-description = Утримує мінімальну частоту ГП
performance-level-profile-min-mclk-description = Утримує мінімальну частоту відеопам'яті
performance-level-profile-peak-description = Утримує максимальні частоти ГП і відеопам'яті
enable-vf-curve = Користувацька крива VF
vf-curve-editing-disabled = Редагування кривої VF вимкнено на сторінці розгону
power-section = Живлення
core-section = Ядро
vram-section = Відеопам'ять
advanced-features = Розширені можливості
enable-locked-clocks = Зафіксовані частоти
max-clock = Максимальна частота
min-clock = Мінімальна частота
pstate-clock-offset = Зсув частоти P-State { $pstate }
pstate-clock = Частота P-State { $pstate }
pstate-clock-voltage = Напруга P-State { $pstate }
language = Мова
language-system-default = Мова системи
language-restart-notice = Перезапустіть інтерфейс LACT, щоб застосувати зміну мови.
detach-page = Відкріпити «{ $page }»
page-detached = Цю сторінку відкрито в іншому вікні.
show-page-window = Перейти до вікна
reattach-page = Повернути до головного вікна
mv = мВ
experimental-features = Експериментальні функції
nvidia-pstate-offsets = Зсуви NVIDIA для кожного P-State
nvidia-pstate-offsets-description = Відкриває доступ до зсувів для станів, відмінних від P0. Типово вимкнено, оскільки жоден відомий пристрій і жодна відома версія драйвера цього не підтримують.
uma-carveout = Обсяг виділеної пам'яті UMA
uma-carveout-caption = Обсяг пам'яті, зарезервованої як виділена відеопам'ять. Щоб зміни набули чинності, потрібне перезавантаження.
pstate = P-State
process-monitor-page = Монітор процесів
nvidia-clock-domains = Додаткові частотні домени NVIDIA
nvidia-clock-domains-description = Дозволяє розгін за допомогою зсувів XBAR/SYS/MSVDD. Перевірено лише на деяких відеокартах; використовується недокументований ABI.
fan-mode = Режим вентиляторів
fan-curve-editor = Редактор кривої вентиляторів
clock-domains-section = Частотні домени
xbar-clock-offset = Зсув частоти XBAR
sys-clock-offset = Зсув частоти SYS
xbar-voltage-offset = Зсув напруги XBAR
sys-voltage-offset = Зсув напруги SYS
