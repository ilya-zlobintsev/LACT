compute-units = Unitats de càlcul
info-page = Informació de maquinari
oc-page = Overclocking
thermals-page = Tèrmics
software-page = Informació del programari
hardware-info = Informació del maquinari
system-section = Sistema
lact-daemon = Dimoni LACT
lact-gui = LACT GUI
kernel-version = Versió del nucli
instance = Instància
device-name = Nom del dispositiu
platform-name = Nom de la plataforma
api-version = Versió de l'API
version = Versió
driver-name = Nom del controlador
driver-version = Versió del controlador
cl-c-version = Versió d'OpenCL C
workgroup-size = Mida del grup de treball
global-memory = Memòria global
local-memory = Memòria local
features = Característiques
extensions = Extensions
show-button = Mostra
device-not-found = No s'ha trobat el dispositiu { $kind }
cache-info = Informació de la memòria cau
amd-cache-desc =
    { $size } L{ $level } { $types } de cau { $shared ->
        [1] local per a cada CU
       *[other] compartida entre { $shared } CUs
    }
nvidia-cache-desc = { $size } L{ $level }
cache-data = Dades
cache-instruction = Instruccions
cache-cpu = CPU
monitoring-section = Monitoratge
temperatures = Temperatures
oc-missing-fan-control-warning = Avís: el suport d'overclocking està desactivat, la funcionalitat de control del ventilador no està disponible.
fan-speed = Velocitat del ventilador
throttling = Limitació
auto-page = Automàtic
curve-page = Corba
static-page = Estàtic
target-temp = Temperatura objectiu
acoustic-limit = Límit acústic
acoustic-target = Objectiu acústic
min-fan-speed = Velocitat mínima del ventilador
zero-rpm = Zero RPM
zero-rpm-stop-temp = Temperatura d'aturada Zero RPM
static-speed = Velocitat estàtica
reset-button = Restableix
pmfw-reset-warning = Avís: això restableix la configuració del firmware del ventilador!
temperature-sensor = Sensor de temperatura
spindown-delay = Retard de desacceleració
spindown-delay-tooltip = Quant de temps ha de romandre la GPU a una temperatura més baixa abans de reduir la velocitat del ventilador
speed-change-threshold = Llindar de canvi de velocitat
automatic-mode-threshold = Llindar del mode automàtic
automatic-mode-threshold-tooltip =
    Canvia el control del ventilador al mode automàtic quan la temperatura estigui per sota d'aquest punt.

    Moltes GPU Nvidia només admeten aturar el ventilador en el mode de control automàtic, mentre que una corba personalitzada té un rang de velocitat limitat, com ara 30-100%.

    Aquesta opció permet eludir aquesta limitació utilitzant només la corba personalitzada quan es supera una temperatura específica, utilitzant el mode automàtic integrat de la targeta que admet zero RPM per sota d'ella.
amd-oc = Overclocking d'AMD
amd-oc-disabled = L’overclocking d’AMD no està habilitat! <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">Algunes funcionalitats no estaran disponibles.</a>
amd-oc-status =
    L'Overclocking d'AMD està actualment: <b>{ $status ->
        [true] Habilitat
        [false] Inhabilitat
       *[other] Desconegut
    }</b>
amd-oc-detected-system-config =
    Configuració del sistema detectada: <b>{ $config ->
        [unsupported] No suportada
       *[other] { $config }
    }</b>
enable-amd-oc-description = Això habilitarà la característica overdrive del controlador amdgpu creant un fitxer a <b>{ $path }</b> i actualitzant l'initramfs. Segur que voleu fer això?
disable-amd-oc = Inhabilita l'Overclocking d'AMD
enable-amd-oc = Habilita l'Overclocking d'AMD
disable-amd-oc-description = Això inhabilitarà el suport d'overclocking d'AMD (overdrive) en el proper reinici.
amd-oc-updating-configuration = S'està actualitzant la configuració (això pot trigar una estona)
amd-oc-updating-done = Configuració actualitzada, reinicieu per aplicar els canvis.
reset-config = Restableix la configuració
reset-config-description = Això restablirà tota la configuració de la GPU als valors per defecte i suprimirà permanentment tots els perfils
apply-button = Aplica
revert-button = Reverteix
power-cap = Límit de potència
watt = W
ghz = GHz
mhz = MHz
mebibyte = MiB
stats-section = Estadístiques
gpu-clock = Rellotge del nucli de la GPU
gpu-clock-avg = Rellotge del nucli de la GPU (Mitjana)
gpu-clock-target = Rellotge del nucli de la GPU (Objectiu)
gpu-voltage = Voltatge de la GPU
gpu-temp = Temperatura
gpu-usage = Ús de la GPU
vram-clock = Rellotge de la VRAM
power-usage = Ús d'energia
no-throttling = No
unknown-throttling = Desconegut
missing-stat = N/A
vram-usage = Ús de la VRAM:
performance-level-auto = Automàtic
performance-level-high = Rellotges més alts
performance-level-low = Rellotges més baixos
performance-level-manual = Manual
performance-level-auto-description = Ajusta automàticament els rellotges de la GPU i la VRAM. (Predeterminat)
performance-level-high-description = Utilitza sempre les velocitats de rellotge més altes per a la GPU i la VRAM
performance-level-low-description = Utilitza sempre les velocitats de rellotge més baixes per a la GPU i la VRAM
performance-level-manual-description = Control manual del rendiment
performance-level = Nivell de rendiment
power-profile-mode = Mode del perfil d'energia
overclock-section = Velocitat de rellotge i voltatge
show-all-pstates = Tots els estats P
pstate-list-description = <b>Els valors següents són compensacions de rellotge per a cada estat P, anant de més alt a més baix.</b>
no-clocks-data = No hi ha dades de rellotges disponibles
reset-oc-tooltip = Avís: això restableix tota la configuració del rellotge als valors predeterminats!
gpu-clock-offset = Compensació del rellotge
max-gpu-voltage = Voltatge màxim
min-gpu-voltage = Voltatge mínim
gpu-voltage-offset = Compensació del voltatge
pstates = Estats d'energia
gpu-pstates = Estats d'energia de la GPU
vram-pstates = Estats d'energia de la VRAM
pstates-manual-needed = Per habilitar la configuració dels estats P, el nivell de rendiment s'ha d'establir a «Manual».
enable-pstate-config = Configuració dels estats P
generate-debug-snapshot = Genera una captura de depuració
dump-vbios = Bolca la VBIOS
reset-all-config = Restableix tota la configuració
stats-update-interval = Interval d'actualització (ms)
historical-data-title = Dades històriques
graphs-per-row = Gràfics per fila:
time-period-seconds = Període de temps (segons):
reset-all-graphs-tooltip = Restableix tots els gràfics
add-graph = Afegeix un gràfic
delete-graph = Suprimeix el gràfic
edit-graphs = Edita
export-csv = Exporta com a CSV
edit-graph-sensors = Edita els sensors del gràfic
reconnecting-to-daemon = S'ha perdut la connexió amb el servei, s'està tornant a connectar...
daemon-connection-lost = Connexió perduda
plot-show-detailed-info = Mostra informació detallada
settings-profile = Perfil de configuració
auto-switch-profiles = Canvia automàticament
add-profile = Afegeix un perfil nou
import-profile = Importa el perfil des d'un fitxer
create-profile = Crea un perfil
name = Nom
profile-copy-from = Copia la configuració de:
create = Crea
cancel = Cancel·la
save = Desa
default-profile = Predeterminat
rename-profile = Reanomena el perfil
rename-profile-from = Reanomena el perfil <b>{ $old_name }</b> a:
delete-profile = Suprimeix el perfil
edit-rules = Edita les regles
edit-rule = Edita la regla
remove-rule = Suprimeix la regla
profile-rules = Regles del perfil
export-to-file = Exporta a un fitxer
profile-activation = Activació
profile-hooks = Ganxos
profile-activation-desc = Activa el perfil '{ $name }' quan:
any-rules-matched = Qualsevol de les regles següents coincideixi:
all-rules-matched = Totes les regles següents coincideixin:
activation-settings-status =
    La configuració d'activació seleccionada està actualment <b>{ $matched ->
        [true] coincident
       *[false] no coincident
    }</b>
activation-auto-switching-disabled = El canvi automàtic de perfil està actualment desactivat
profile-hook-command = Executa una ordre quan el perfil '{ $cmd }' estigui:
profile-hook-activated = Activat:
profile-hook-deactivated = Desactivat:
profile-hook-note = Nota: aquestes ordres s'executen com a root pel dimoni LACT i no tenen accés a l'entorn d'escriptori. Com a tal, no es poden utilitzar directament per llançar aplicacions gràfiques.
profile-rule-process-tab = S'està executant un procés
profile-rule-gamemode-tab = El mode de joc està actiu
profile-rule-process-name = Nom del procés:
profile-rule-args-contain = Els arguments contenen:
profile-rule-specific-process = Amb un procés específic:
amd-oc-description =
    { $config ->
        [rpm-ostree] Aquesta opció activarà o desactivarà el suport per a AMD overdrive establint paràmetres de boot mitjançant <b>rpm-ostree</b>.
        [unsupported]
            El sistema actual no es reconeix com a compatible per a la configuració automàtica d'overdrive.
            Pots intentar activar l'overclocking des de LACT, però podria ser necessari regenerar manualment l'initramfs perquè tingui efecte.
            Si això falla, una opció alternativa és afegir <b>amdgpu.ppfeaturemask=0xffffffff</b> com a paràmetre de boot al bootloader.
       *[other] Aquesta opció activarà o desactivarà el suport per a AMD overdrive creant un fitxer a <b>{ $path }</b> i actualitzant l'initramfs.
    }

    Consulta <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">la wiki</a> per a més informació.
manual-level-needed = El nivell de rendiment ha d'estar configurat a "manual" per utilitzar els estats i modes d'energia
exit = Sortir
gibibyte = GiB
crash-page-title = L'aplicació ha fallat
bytes = bytes
kibibyte = KiB
theme-auto = Automàtic
hw-ip-info = Informació IP del maquinari
hw-queues = Cues
theme = Tema
vf-curve-editor = Editor de corba VF
nvidia-vf-curve-warning =
    L’editor de corba tensió-freqüència depèn de funcionalitats del controlador que no estan documentades.
    No hi ha garanties pel que fa al seu comportament, seguretat o disponibilitat.
    <span weight="heavy" underline="single">Usa-ho sota la teva pròpia responsabilitat</span>.
voltage = Voltatge
frequency = Freqüència
vf-active-curve = Corba Activa
vf-base-curve = Corba Base
vf-curve-visible-range = Rang Visible (%):
vf-curve-visible-range-to = a
vf-curve-flatten-right = Aplanar la corba cap a la dreta
about = Sobre
daemon = Dimoni
preferences = Preferències
ui = UI
language = Llenguatge
language-system-default = Valor per defecte de sistema
pcie-speed = Velocitat de l'enllaç PCIe
confirm = Confirma
confirm-settings = Confirma la configuració
settings-confirmation = Voleu mantenir la configuració nova? (Es revertirà d'aquí a { $seconds_left } segons)
error-heading = Error
daemon-info-heading = Informació del dimoni
version-mismatch-description =
    Les versions de la interfície gràfica i del dimoni no coincideixen ({ $gui_version }-{ $gui_commit } i { $daemon_version }-{ $daemon_commit })!
    Si heu actualitzat LACT, cal que reinicieu el servei.
close = Tanca
menu = Menú
displays-page = Informació de les pantalles
display-title = Pantalla { $identifier }
display-manufacturer = Fabricant
display-product-code = Codi de producte
display-model = Model
display-physical-size = Mida física
display-connection = Connexió
display-manufacture-date = Data de fabricació
vf-curve-flatten-selection = Aplana la selecció
displays-missing = No s'ha detectat cap pantalla
gtt-usage = Ús de GTT:
color-scheme = Esquema de colors
color-scheme-auto = Sistema
color-scheme-light = Clar
color-scheme-dark = Fosc
power-mizer-mode = Mode PowerMizer
power-mizer-mode-auto = Automàtic
power-mizer-mode-adaptive = Adaptatiu
power-mizer-mode-prefer-maximum-performance = Prefereix el rendiment màxim
power-mizer-mode-prefer-consistent-performance = Prefereix un rendiment constant
power-mizer-mode-auto-description = Deixa que el controlador triï la política de rendiment.
power-mizer-mode-adaptive-description = Ajusta els rellotges de la GPU segons l'ús de la GPU.
power-mizer-mode-prefer-maximum-performance-description = Afavoreix el rendiment màxim dins dels límits del controlador.
power-mizer-mode-prefer-consistent-performance-description = Fixa els rellotges base de la GPU.
service-explanation =
    Per aplicar la configuració de la GPU cal el servei del sistema de LACT.
    Sense aquest servei, LACT s'executa en mode autònom, en què només hi ha disponibles la informació i el monitoratge.
service-connection-status = Estat de la connexió
service-status = Estat del servei
service-permission-denied =
    S'ha denegat el permís: el servei no està configurat per permetre connexions del vostre usuari.
    Consulteu <a href="https://github.com/ilya-zlobintsev/lact#configuration">GitHub</a> per obtenir més informació
service-connected = connectat
service-version = Versió del servei
service-version-mismatch = no coincident
service-logs = Registres del servei
service-start = Inicia
service-stop = Atura
service-restart = Reinicia
service-disconnected = no connectat
gui-version = Versió de la interfície gràfica
gpu-voltage-boost = Augment de voltatge
gpu-voltage-boost-tooltip = Controla quina part del marge de voltatge addicional definit pel controlador està disponible. El 100 % vol dir tot aquest marge, no el 100 % del voltatge total de la GPU. Més marge pot mantenir velocitats de rellotge més altes, però augmenta el consum d'energia i la calor.
no-fan-detected = No s'ha detectat cap ventilador
no-sensors-found = No s'ha trobat cap sensor
service-autostart = Inicia automàticament en arrencar
service-autostart-disable = Inhabilita també l'inici automàtic
reset-now-button = Restableix ara
default-button = Per defecte
service-setup-title = Configuració del servei
setup-error = Error de configuració: { $error }
extra-clocks = Rellotges addicionals
performance-level-profile-standard = Perfilatge estàndard
performance-level-profile-min-sclk = Perfilatge amb el rellotge de la GPU més baix
performance-level-profile-min-mclk = Perfilatge amb el rellotge de la VRAM més baix
performance-level-profile-peak = Perfilatge al màxim
performance-level-profile-standard-description = Mode de perfilatge fix
performance-level-profile-min-sclk-description = Força el rellotge de la GPU al nivell més baix
performance-level-profile-min-mclk-description = Força el rellotge de la VRAM al nivell més baix
performance-level-profile-peak-description = Força els rellotges de la GPU i la VRAM als nivells més alts
enable-vf-curve = Corba VF personalitzada
vf-curve-editing-disabled = L'edició de la corba VF està inhabilitada a la pàgina d'OC
power-section = Energia
core-section = Nucli
vram-section = VRAM
advanced-features = Funcionalitats avançades
enable-locked-clocks = Rellotges fixos
max-clock = Rellotge màxim
min-clock = Rellotge mínim
pstate-clock-offset = Compensació del rellotge de l'estat P { $pstate }
pstate-clock = Rellotge de l'estat P { $pstate }
pstate-clock-voltage = Voltatge de l'estat P { $pstate }
language-restart-notice = Reinicieu la interfície gràfica de LACT per aplicar els canvis d'idioma.
detach-page = Separa { $page }
page-detached = Aquesta pàgina està oberta en una altra finestra.
show-page-window = Enfoca la finestra
reattach-page = Torna a la finestra principal
mv = mV
experimental-features = Funcionalitats experimentals
nvidia-pstate-offsets = Compensacions per estat P de NVIDIA
nvidia-pstate-offsets-description = Mostra les compensacions dels estats diferents de P0. Està inhabilitat per defecte perquè no se'n coneix cap dispositiu ni versió de controlador compatible.
uma-carveout = Mida de la reserva UMA
uma-carveout-caption = Quantitat de memòria reservada com a VRAM dedicada. Cal reiniciar perquè tingui efecte.
pstate = Estat d'energia
process-monitor-page = Monitor de processos
nvidia-clock-domains = Dominis de rellotge addicionals de NVIDIA
nvidia-clock-domains-description = Permet l'overclocking mitjançant compensacions XBAR/SYS/MSVDD. S'ha provat en una selecció limitada de maquinari i utilitza una ABI no documentada.
fan-mode = Mode del ventilador
fan-curve-editor = Editor de la corba del ventilador
clock-domains-section = Dominis de rellotge
xbar-clock-offset = Compensació del rellotge XBAR
sys-clock-offset = Compensació del rellotge SYS
xbar-voltage-offset = Compensació del voltatge XBAR
sys-voltage-offset = Compensació del voltatge SYS
