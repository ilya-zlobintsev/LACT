language = Språk
language-system-default = Systemets standard
compute-units = Beräkningsenheter
language-restart-notice = Starta om LACT GUI för att tillämpa språkändringarna.
experimental-features = Experimentella funktioner
nvidia-pstate-offsets = NVIDIA-offset per P-tillstånd
nvidia-pstate-offsets-description = Visa offsetvärden för andra tillstånd än P0. Inaktiverat som standard eftersom ingen känd enhet eller drivrutin stöder funktionen.
info-page = Hårdvaruinformation
oc-page = Överklockning
thermals-page = Temperaturer
software-page = Programvaruinformation
displays-page = Bildskärmsinformation
detach-page = Lossa { $page }
page-detached = Den här sidan är öppen i ett annat fönster.
show-page-window = Visa fönster
reattach-page = Återgå till huvudfönstret
hardware-info = Hårdvaruinformation
system-section = System
lact-daemon = LACT-demon
lact-gui = LACT GUI
kernel-version = Kärnversion
instance = Instans
device-name = Enhetsnamn
platform-name = Plattformsnamn
api-version = API-version
version = Version
driver-name = Drivrutinsnamn
driver-version = Drivrutinsversion
cl-c-version = OpenCL C-version
workgroup-size = Arbetsgruppsstorlek
global-memory = Globalt minne
local-memory = Lokalt minne
features = Funktioner
extensions = Tillägg
show-button = Visa
device-not-found = Enheten { $kind } hittades inte
cache-info = Cacheinformation
hw-ip-info = Maskinvaru-IP-information
hw-queues = Köer
amd-cache-desc =
    { $size } L{ $level } { $types }-cache { $shared ->
        [1] lokal för varje CU
       *[other] delad mellan { $shared } CU:er
    }
nvidia-cache-desc = { $size } L{ $level }
cache-data = Data
cache-instruction = Instruktion
cache-cpu = CPU
monitoring-section = Övervakning
temperatures = Temperaturer
oc-missing-fan-control-warning = Varning: stöd för överklockning är inaktiverat, så fläktstyrning är inte tillgänglig.
fan-speed = Fläkthastighet
no-fan-detected = Ingen fläkt hittades
no-sensors-found = Inga sensorer hittades
throttling = Frekvensbegränsning
auto-page = Automatiskt
curve-page = Kurva
static-page = Konstant
target-temp = Måltemperatur
acoustic-limit = Akustisk gräns
acoustic-target = Akustiskt mål
min-fan-speed = Lägsta fläkthastighet
zero-rpm = Noll varv/min
zero-rpm-stop-temp = Stopptemperatur för noll varvtal
static-speed = Statisk hastighet
reset-button = Återställ
reset-now-button = Återställ nu
default-button = Standard
pmfw-reset-warning = Varning: detta återställer fläktens inställningar i den fasta programvaran!
temperature-sensor = Temperatursensor
spindown-delay = Fördröjning innan fläkten saktar ned
spindown-delay-tooltip = Hur länge GPU:n måste hålla en lägre temperatur innan fläkthastigheten sänks
speed-change-threshold = Tröskelvärde för hastighetsändring
automatic-mode-threshold = Tröskelvärde för automatiskt läge
performance-level-auto = Automatiskt
default-profile = Standard
theme-auto = Automatiskt
color-scheme-auto = System
automatic-mode-threshold-tooltip =
    Växla fläktstyrningen till automatiskt läge när temperaturen understiger detta värde.

    Många Nvidia-GPU:er stöder endast att fläkten stannar i det automatiska fläktläget, medan en anpassad kurva har ett begränsat hastighetsintervall, till exempel 30–100 %.

    Med det här alternativet kan du kringgå begränsningen genom att använda den anpassade kurvan endast över en viss temperatur. Under den temperaturen används kortets inbyggda automatiska läge, som stöder noll varv/min.
amd-oc = Överklockning av AMD
amd-oc-disabled = Överklockning av AMD är inte aktiverad! <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">Vissa funktioner är inte tillgängliga.</a>
amd-oc-status =
    Överklockning av AMD är för närvarande: <b>{ $status ->
        [true] Aktiverad
        [false] Inaktiverad
       *[other] Okänd
    }</b>
amd-oc-detected-system-config =
    Identifierad systemkonfiguration: <b>{ $config ->
        [unsupported] Stöds inte
       *[other] { $config }
    }</b>
amd-oc-description =
    { $config ->
        [rpm-ostree] Det här alternativet växlar stöd för AMD Overdrive genom att ange startflaggor med <b>rpm-ostree</b>.
        [unsupported]
            Det aktuella systemet känns inte igen som ett system som stöder automatisk konfiguration av Overdrive.
            Du kan försöka aktivera överklockning i LACT, men du kan behöva återskapa initramfs manuellt för att ändringen ska börja gälla.
            Om det inte fungerar kan du i stället lägga till <b>amdgpu.ppfeaturemask=0xffffffff</b> som startparameter i starthanteraren.
       *[other] Det här alternativet växlar stöd för AMD Overdrive genom att skapa en fil på <b>{ $path }</b> och uppdatera initramfs.
    }

    Mer information finns i <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">wikin</a>.
enable-amd-oc-description = Detta aktiverar Overdrive-funktionen i drivrutinen amdgpu genom att skapa en fil på <b>{ $path }</b> och uppdatera initramfs. Vill du fortsätta?
disable-amd-oc = Inaktivera överklockning av AMD
enable-amd-oc = Aktivera överklockning av AMD
disable-amd-oc-description = Stöd för AMD-överklockning (Overdrive) inaktiveras vid nästa omstart.
amd-oc-updating-configuration = Uppdaterar konfigurationen (det kan ta en stund)
amd-oc-updating-done = Konfigurationen har uppdaterats. Starta om för att tillämpa ändringarna.
reset-config = Återställ konfigurationen
reset-config-description = Detta återställer alla GPU-inställningar till standardvärdena och tar bort alla profiler permanent
apply-button = Verkställ
confirm = Bekräfta
confirm-settings = Bekräfta inställningarna
revert-button = Återgå
settings-confirmation = Vill du behålla de nya inställningarna? Återställer om { $seconds_left } sekunder
power-cap = Effektgräns
power-section = Effekt
watt = W
ghz = GHz
mhz = MHz
mv = mV
bytes = byte
kibibyte = KiB
mebibyte = MiB
gibibyte = GiB
stats-section = Statistik
gpu-clock = GPU-kärnfrekvens
core-section = Kärna
gpu-clock-avg = GPU-kärnfrekvens (medelvärde)
gpu-clock-target = GPU-kärnfrekvens (mål)
gpu-voltage = GPU-spänning
gpu-temp = Temperatur
gpu-usage = GPU-användning
vram-clock = VRAM-frekvens
vram-section = VRAM
power-usage = Effektförbrukning
extra-clocks = Extra klockfrekvenser
no-throttling = Nej
unknown-throttling = Okänd
missing-stat = Ej tillgängligt
vram-usage = VRAM-användning:
gtt-usage = GTT-användning:
uma-carveout = UMA-reserverad minnesstorlek
uma-carveout-caption = Mängden minne som reserveras som dedikerat VRAM. Kräver omstart för att börja gälla.
performance-level-high = Högsta klockfrekvenser
performance-level-low = Lägsta klockfrekvenser
performance-level-manual = Manuellt
performance-level-profile-standard = Standardprofil
performance-level-profile-min-sclk = Profil med lägsta GPU-frekvens
performance-level-profile-min-mclk = Profil med lägsta VRAM-frekvens
performance-level-profile-peak = Maximal prestandaprofil
performance-level-auto-description = Justera GPU- och VRAM-frekvenser automatiskt. (Standard)
performance-level-high-description = Använd alltid de högsta frekvenserna för GPU och VRAM
performance-level-low-description = Använd alltid de lägsta frekvenserna för GPU och VRAM
performance-level-manual-description = Manuell prestandastyrning
performance-level-profile-standard-description = Fast prestandaprofil
performance-level-profile-min-sclk-description = Tvingar GPU-frekvensen till den lägsta nivån
performance-level-profile-min-mclk-description = Tvingar VRAM-frekvensen till den lägsta nivån
performance-level-profile-peak-description = Tvingar GPU- och VRAM-frekvenserna till de högsta nivåerna
performance-level = Prestandanivå
power-profile-mode = Effektprofilsläge
manual-level-needed = Prestandanivån måste vara inställd på ”Manuellt” för att använda effekttillstånd och effektlägen
power-mizer-mode = PowerMizer-läge
power-mizer-mode-auto = Automatiskt
power-mizer-mode-adaptive = Adaptivt
power-mizer-mode-prefer-maximum-performance = Föredra maximal prestanda
power-mizer-mode-prefer-consistent-performance = Föredra jämn prestanda
power-mizer-mode-auto-description = Låt drivrutinen välja prestandapolicy.
power-mizer-mode-adaptive-description = Justera GPU-frekvenser utifrån GPU-användningen.
power-mizer-mode-prefer-maximum-performance-description = Prioritera maximal prestanda inom drivrutinens gränser.
power-mizer-mode-prefer-consistent-performance-description = Lås till GPU:ns basfrekvenser.
overclock-section = Klockfrekvens och spänning
advanced-features = Avancerade funktioner
show-all-pstates = Alla P-tillstånd
enable-locked-clocks = Låsta klockfrekvenser
enable-vf-curve = Anpassad spännings-/frekvenskurva
pstate-list-description = <b>Följande värden är frekvensförskjutningar för P-tillstånden, från högsta till lägsta.</b>
no-clocks-data = Ingen klockdata tillgänglig
reset-oc-tooltip = Varning: detta återställer alla klockinställningar till standardvärdena!
vf-curve-editor = Redigerare för spännings-/frekvenskurva
nvidia-vf-curve-warning =
    Redigeraren för spännings-/frekvenskurvan använder odokumenterad funktionalitet i drivrutinen.
    <span weight = "heavy" underline = "single">Använd på egen risk</span>.
voltage = Spänning
frequency = Frekvens
vf-active-curve = Aktiv kurva
vf-base-curve = Baskurva
vf-curve-visible-range = Synligt intervall (%):
vf-curve-visible-range-to = till
vf-curve-flatten-right = Gör kurvan plan åt höger
vf-curve-flatten-selection = Platta till markeringen
vf-curve-editing-disabled = Redigering av spännings-/frekvenskurvan är inaktiverad på sidan för överklockning
gpu-clock-offset = Frekvensförskjutning
max-clock = Högsta frekvens
max-gpu-voltage = Högsta spänning
min-clock = Lägsta frekvens
min-gpu-voltage = Lägsta spänning
gpu-voltage-offset = Spänningsförskjutning
gpu-voltage-boost = Spänningsökning
gpu-voltage-boost-tooltip = Styr hur mycket av det extra spänningsutrymme som drivrutinen medger som är tillgängligt. 100 % betyder hela detta utrymme, inte 100 % av GPU:ns totala spänning. Större spänningsutrymme kan hålla uppe högre frekvenser men ökar effektförbrukningen och värmeutvecklingen.
pstate-clock-offset = Frekvensförskjutning för P-tillstånd { $pstate }
pstate-clock = Frekvens för P-tillstånd { $pstate }
pstate-clock-voltage = Spänning för P-tillstånd { $pstate }
pstate = Effekttillstånd
pstates = Effekttillstånd
gpu-pstates = GPU-effekttillstånd
vram-pstates = VRAM-effekttillstånd
pstates-manual-needed = Prestandanivån måste vara inställd på Manuellt för att konfigurera P-tillstånd.
enable-pstate-config = Konfiguration av P-tillstånd
menu = Meny
generate-debug-snapshot = Skapa felsökningsögonblicksbild
dump-vbios = Dumpa VBIOS
reset-all-config = Återställ all konfiguration
stats-update-interval = Uppdateringsintervall (ms)
historical-data-title = Historik
graphs-per-row = Diagram per rad:
time-period-seconds = Tidsperiod (sekunder):
reset-all-graphs-tooltip = Återställ alla diagram till standardvärden
add-graph = Lägg till diagram
delete-graph = Ta bort diagram
edit-graphs = Redigera
export-csv = Exportera som CSV
edit-graph-sensors = Redigera diagramsensorer
error-heading = Fel
daemon-info-heading = Demoninformation
reconnecting-to-daemon = Anslutningen till tjänsten förlorades, återansluter…
daemon-connection-lost = Anslutningen bröts
service-explanation =
    För att tillämpa GPU-inställningar krävs LACT-systemtjänsten.
    Utan den körs LACT i fristående läge, där endast information och övervakning är tillgängliga.
service-setup-title = Tjänstinställningar
setup-error = Konfigurationsfel: { $error }
service-connection-status = Anslutningsstatus
service-status = Tjänststatus
service-permission-denied =
    Åtkomst nekas. Tjänsten är inte konfigurerad för att tillåta anslutningar från din användare.
    Mer information finns på <a href="https://github.com/ilya-zlobintsev/lact#configuration">GitHub</a>
service-connected = ansluten
service-disconnected = inte ansluten
service-version = Tjänstversion
gui-version = GUI-version
service-version-mismatch = matchar inte
service-logs = Tjänstloggar
service-start = Starta
service-stop = Stoppa
service-restart = Starta om
service-autostart = Starta automatiskt vid uppstart
service-autostart-disable = Inaktivera även automatisk start
version-mismatch-description =
    Versionerna av GUI och demon stämmer inte överens ({ $gui_version }-{ $gui_commit } mot { $daemon_version }-{ $daemon_commit })!
    Om du har uppdaterat LACT behöver du starta om tjänsten.
plot-show-detailed-info = Visa detaljerad information
display-title = Bildskärm { $identifier }
display-manufacturer = Tillverkare
display-product-code = Produktkod
display-model = Modell
display-physical-size = Fysisk storlek
display-connection = Anslutning
display-manufacture-date = Tillverkningsdatum
displays-missing = Inga bildskärmar hittades
settings-profile = Inställningsprofil
auto-switch-profiles = Växla automatiskt
add-profile = Lägg till ny profil
import-profile = Importera profil från fil
create-profile = Skapa profil
name = Namn
profile-copy-from = Kopiera inställningar från:
create = Skapa
cancel = Avbryt
close = Stäng
save = Spara
rename-profile = Byt namn på profil
rename-profile-from = Byt namn på profilen <b>{ $old_name }</b> till:
delete-profile = Ta bort profil
edit-rules = Redigera regler
edit-rule = Redigera regel
remove-rule = Ta bort regel
profile-rules = Profilregler
export-to-file = Exportera till fil
profile-activation = Aktivering
profile-hooks = Krokar
profile-activation-desc = Aktivera profilen ”{ $name }” när:
any-rules-matched = Någon av följande regler matchar:
all-rules-matched = Alla följande regler matchar:
activation-settings-status =
    De valda aktiveringsinställningarna <b>{ $matched ->
        [true] matchar
       *[false] matchar inte
    }</b>
activation-auto-switching-disabled = Automatisk profilväxling är inaktiverad
profile-hook-command = Kör ett kommando när profilen ”{ $cmd }” är:
profile-hook-activated = Aktiverad:
profile-hook-deactivated = Inaktiverad:
profile-hook-note = Obs! Dessa kommandon körs som root av LACT-demonen och har inte åtkomst till skrivbordsmiljön. Därför kan de inte användas direkt för att starta grafiska program.
profile-rule-process-tab = En process körs
profile-rule-gamemode-tab = GameMode är aktivt
profile-rule-process-name = Processnamn:
profile-rule-args-contain = Argumenten innehåller:
profile-rule-specific-process = Med en viss process:
theme = Tema
preferences = Inställningar
ui = Gränssnitt
daemon = Demon
about = Om
color-scheme = Färgschema
color-scheme-light = Ljust
color-scheme-dark = Mörkt
crash-page-title = Programmet har kraschat
exit = Avsluta
process-monitor-page = Processövervakare
pcie-speed = PCIe-länkhastighet
nvidia-clock-domains = Ytterligare NVIDIA-klockdomäner
nvidia-clock-domains-description = Tillåt överklockning med XBAR/SYS/MSVDD-offsets. Har testats på ett begränsat urval av hårdvara och använder ett odokumenterat ABI.
fan-mode = Fläkt läge
fan-curve-editor = Redigerare för fläktkurvor
clock-domains-section = Klockdomäner
xbar-clock-offset = XBAR-klockförskjutning
sys-clock-offset = SYS klockförskjutning
xbar-voltage-offset = XBAR spänningsförskjutning
sys-voltage-offset = SYS spänningsförskjutning
