compute-units = コンピュートユニット
language = 言語
language-system-default = システムの既定
language-restart-notice = 言語の変更を適用するには LACT GUI を再起動してください。
experimental-features = 実験的機能
nvidia-pstate-offsets = NVIDIA P-State ごとのオフセット
nvidia-pstate-offsets-description = P0 以外のステートのオフセットを表示します。対応する既知のデバイス／ドライババージョンが存在しないため、既定で無効になっています。
nvidia-clock-domains = NVIDIA 追加クロックドメイン
nvidia-clock-domains-description = XBAR/SYS/MSVDD オフセットを使用したオーバークロックを許可します。限られたハードウェアでのみテストされており、非公開の ABI を使用します。
info-page = ハードウェア情報
oc-page = オーバークロック
thermals-page = 温度・ファン
software-page = ソフトウェア情報
displays-page = ディスプレイ情報
process-monitor-page = プロセスモニター
detach-page = { $page } を切り離す
page-detached = このページは別ウィンドウで開いています。
show-page-window = ウィンドウにフォーカス
reattach-page = メインウィンドウに戻す
hardware-info = ハードウェア情報
system-section = システム
lact-daemon = LACT デーモン
lact-gui = LACT GUI
kernel-version = カーネルバージョン
instance = インスタンス
device-name = デバイス名
platform-name = プラットフォーム名
api-version = API バージョン
version = バージョン
driver-name = ドライバ名
driver-version = ドライババージョン
cl-c-version = OpenCL C バージョン
workgroup-size = ワークグループサイズ
global-memory = グローバルメモリ
local-memory = ローカルメモリ
features = 機能
extensions = 拡張機能
show-button = 表示
device-not-found = { $kind } デバイスが見つかりません
cache-info = キャッシュ情報
hw-ip-info = ハードウェア IP 情報
hw-queues = キュー
amd-cache-desc =
    { $size } L{ $level } { $types } キャッシュ ({ $shared ->
        [1] 各 CU 専用
       *[other] { $shared } CU 間で共有
    })
nvidia-cache-desc = { $size } L{ $level }
cache-data = データ
cache-instruction = 命令
cache-cpu = CPU
pcie-speed = PCIe リンク速度
monitoring-section = 監視
temperatures = 温度
oc-missing-fan-control-warning = 警告: オーバークロックサポートが無効になっているため、ファン制御機能は利用できません。
fan-speed = ファン速度
no-fan-detected = ファンが検出されません
no-sensors-found = センサーが見つかりません
throttling = スロットリング
fan-mode = ファンモード
fan-curve-editor = ファンカーブエディタ
auto-page = 自動
curve-page = カーブ
static-page = 固定
target-temp = 目標温度
acoustic-limit = 静音上限
acoustic-target = 静音目標
min-fan-speed = 最小ファン速度
zero-rpm = ゼロ RPM
zero-rpm-stop-temp = ゼロ RPM 停止温度
static-speed = 固定速度
reset-button = リセット
reset-now-button = 今すぐリセット
default-button = 既定
pmfw-reset-warning = 警告: ファンファームウェアの設定をリセットします！
temperature-sensor = 温度センサー
spindown-delay = 減速遅延
spindown-delay-tooltip = GPU 温度が下がってからファンを減速させ始めるまでの待機時間
speed-change-threshold = 速度変更のしきい値
automatic-mode-threshold = 自動モードのしきい値
automatic-mode-threshold-tooltip =
    温度がこの値を下回ったときにファン制御を自動モードへ切り替えます。

    多くの NVIDIA GPU では自動ファン制御モードでのみファン停止に対応しており、カスタムカーブでは 30〜100% などの範囲に制限されます。

    このオプションを使うと、指定温度以上でのみカスタムカーブを使用し、それ未満ではゼロ RPM に対応したカード内蔵の自動モードを使用することでこの制限を回避できます。
amd-oc = AMD オーバークロック
amd-oc-disabled = AMD オーバークロックが有効になっていません！<a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">一部の機能は利用できません。</a>
amd-oc-status =
    AMD オーバークロックの現在の状態: <b>{ $status ->
        [true] 有効
        [false] 無効
       *[other] 不明
    }</b>
amd-oc-detected-system-config =
    検出されたシステム構成: <b>{ $config ->
        [unsupported] 未サポート
       *[other] { $config }
    }</b>
amd-oc-description =
    { $config ->
        [rpm-ostree] このオプションは <b>rpm-ostree</b> 経由でブートフラグを設定し、AMD overdrive サポートを切り替えます。
        [unsupported]
            現在のシステムは自動 overdrive 設定のサポート対象として認識されませんでした。
            LACT からオーバークロックを有効化することは試せますが、反映には手動で initramfs を再生成する必要がある場合があります。
            失敗した場合は、ブートローダーのブートパラメータに <b>amdgpu.ppfeaturemask=0xffffffff</b> を追加する方法で代替できます。
       *[other] このオプションは <b>{ $path }</b> にファイルを作成して initramfs を更新し、AMD overdrive サポートを切り替えます。
    }

    詳細は <a href="https://github.com/ilya-zlobintsev/LACT/wiki/Overclocking-(AMD)">Wiki</a> を参照してください。
enable-amd-oc-description = <b>{ $path }</b> にファイルを作成して initramfs を更新し、amdgpu ドライバの overdrive 機能を有効化します。実行してもよろしいですか？
disable-amd-oc = AMD オーバークロックを無効化
enable-amd-oc = AMD オーバークロックを有効化
disable-amd-oc-description = 次回の再起動時に AMD オーバークロックサポート (overdrive) を無効化します。
amd-oc-updating-configuration = 設定を更新しています (しばらく時間がかかる場合があります)
amd-oc-updating-done = 設定を更新しました。変更を適用するには再起動してください。
reset-config = 設定をリセット
reset-config-description = すべての GPU 設定を既定値に戻し、すべてのプロファイルを完全に削除します
apply-button = 適用
confirm = 確定
confirm-settings = 設定の確認
revert-button = 元に戻す
settings-confirmation = 新しい設定を維持しますか？ ({ $seconds_left } 秒後に元に戻ります)
power-cap = 電力制限
power-section = 電力
watt = W
ghz = GHz
mhz = MHz
mv = mV
bytes = バイト
kibibyte = KiB
mebibyte = MiB
gibibyte = GiB
stats-section = 統計
gpu-clock = GPU コアクロック
core-section = コア
gpu-clock-avg = GPU コアクロック (平均)
gpu-clock-target = GPU コアクロック (目標)
gpu-voltage = GPU 電圧
gpu-temp = 温度
gpu-usage = GPU 使用率
vram-clock = VRAM クロック
vram-section = VRAM
clock-domains-section = クロックドメイン
power-usage = 消費電力
extra-clocks = 追加クロック
no-throttling = なし
unknown-throttling = 不明
missing-stat = N/A
vram-usage = VRAM 使用量:
gtt-usage = GTT 使用量:
uma-carveout = UMA 予約サイズ
uma-carveout-caption = 専用 VRAM として予約するメモリ量。反映には再起動が必要です。
performance-level-auto = 自動
performance-level-high = 最高クロック
performance-level-low = 最低クロック
performance-level-manual = 手動
performance-level-profile-standard = プロファイリング (標準)
performance-level-profile-min-sclk = プロファイリング (最低 GPU クロック)
performance-level-profile-min-mclk = プロファイリング (最低 VRAM クロック)
performance-level-profile-peak = プロファイリング (ピーク)
performance-level-auto-description = GPU と VRAM のクロックを自動で調整します。(既定)
performance-level-high-description = GPU と VRAM で常に最高のクロック速度を使用します
performance-level-low-description = GPU と VRAM で常に最低のクロック速度を使用します
performance-level-manual-description = 手動でパフォーマンスを制御します
performance-level-profile-standard-description = 固定プロファイリングモード
performance-level-profile-min-sclk-description = GPU クロックを最低レベルに固定します
performance-level-profile-min-mclk-description = VRAM クロックを最低レベルに固定します
performance-level-profile-peak-description = GPU と VRAM のクロックを最高レベルに固定します
performance-level = パフォーマンスレベル
power-profile-mode = 電源プロファイルモード
manual-level-needed = 電源ステートやモードを使用するには、パフォーマンスレベルを「手動」に設定する必要があります
power-mizer-mode = PowerMizer モード
power-mizer-mode-auto = 自動
power-mizer-mode-adaptive = 適応型
power-mizer-mode-prefer-maximum-performance = 最高パフォーマンス優先
power-mizer-mode-prefer-consistent-performance = 安定したパフォーマンス優先
power-mizer-mode-auto-description = パフォーマンスポリシーの選択をドライバに任せます。
power-mizer-mode-adaptive-description = GPU 使用率に応じて GPU クロックを調整します。
power-mizer-mode-prefer-maximum-performance-description = ドライバの制限内で最高パフォーマンスを優先します。
power-mizer-mode-prefer-consistent-performance-description = GPU ベースクロックに固定します。
overclock-section = クロック速度と電圧
advanced-features = 高度な機能
show-all-pstates = すべての P-State
enable-locked-clocks = クロック固定
enable-vf-curve = カスタム VF カーブ
pstate-list-description = <b>以下の値は各 P-State のクロックオフセットです (高い順)。</b>
no-clocks-data = 利用可能なクロックデータがありません
reset-oc-tooltip = 警告: すべてのクロック設定を既定値にリセットします！
vf-curve-editor = VF カーブエディタ
nvidia-vf-curve-warning =
    電圧-周波数カーブエディタは非公開のドライバ機能に依存しています。
    <span weight = "heavy" underline = "single">自己責任で使用してください</span>。
voltage = 電圧
frequency = 周波数
vf-active-curve = アクティブカーブ
vf-base-curve = ベースカーブ
vf-curve-visible-range = 表示範囲 (%):
vf-curve-visible-range-to = 〜
vf-curve-flatten-right = 右側を平坦化
vf-curve-flatten-selection = 選択範囲を平坦化
vf-curve-editing-disabled = OC ページで VF カーブ編集が無効になっています
gpu-clock-offset = クロックオフセット
max-clock = 最大クロック
max-gpu-voltage = 最大電圧
min-clock = 最小クロック
min-gpu-voltage = 最小電圧
gpu-voltage-offset = 電圧オフセット
gpu-voltage-boost = 電圧ブースト
gpu-voltage-boost-tooltip = ドライバで定義された追加電圧マージンのうち、どれだけを利用可能にするかを制御します。100% は GPU 総電圧の 100% ではなく、このマージン全体を意味します。マージンを増やすと高クロックを維持しやすくなりますが、消費電力と発熱も増加します。
xbar-clock-offset = XBAR クロックオフセット
sys-clock-offset = SYS クロックオフセット
xbar-voltage-offset = XBAR 電圧オフセット
sys-voltage-offset = SYS 電圧オフセット
pstate-clock-offset = P-State { $pstate } クロックオフセット
pstate-clock = P-State { $pstate } クロック
pstate-clock-voltage = P-State { $pstate } 電圧
pstate = 電源ステート
pstates = 電源ステート
gpu-pstates = GPU 電源ステート
vram-pstates = VRAM 電源ステート
pstates-manual-needed = P-State 設定を有効にするには、パフォーマンスレベルを「手動」に設定する必要があります。
enable-pstate-config = P-State 設定
menu = メニュー
generate-debug-snapshot = デバッグスナップショットを生成
dump-vbios = VBIOS をダンプ
reset-all-config = すべての設定をリセット
stats-update-interval = 更新間隔 (ms)
historical-data-title = 履歴データ
graphs-per-row = 1 行あたりのグラフ数:
time-period-seconds = 表示期間 (秒):
reset-all-graphs-tooltip = すべてのグラフを既定に戻す
add-graph = グラフを追加
delete-graph = グラフを削除
edit-graphs = 編集
export-csv = CSV としてエクスポート
edit-graph-sensors = グラフのセンサーを編集
error-heading = エラー
daemon-info-heading = デーモン情報
reconnecting-to-daemon = サービスへの接続が切れました。再接続しています...
daemon-connection-lost = 接続が切れました
service-explanation =
    GPU 設定を適用するには LACT システムサービスが必要です。
    サービスがない場合、LACT はスタンドアロンモードで動作し、情報表示と監視のみ利用できます。
service-setup-title = サービスセットアップ
setup-error = セットアップエラー: { $error }
service-connection-status = 接続状態
service-status = サービス状態
service-permission-denied =
    権限がありません。お使いのユーザーからの接続を許可するようサービスが設定されていません。
    詳細は <a href="https://github.com/ilya-zlobintsev/lact#configuration">GitHub</a> を参照してください
service-connected = 接続済み
service-disconnected = 未接続
service-version = サービスバージョン
gui-version = GUI バージョン
service-version-mismatch = 不一致
service-logs = サービスログ
service-start = 開始
service-stop = 停止
service-restart = 再起動
service-autostart = 起動時に自動開始
service-autostart-disable = 自動開始も無効にする
version-mismatch-description =
    GUI とデーモンのバージョンが一致しません ({ $gui_version }-{ $gui_commit } vs { $daemon_version }-{ $daemon_commit })！
    LACT を更新した場合は、サービスを再起動する必要があります。
plot-show-detailed-info = 詳細情報を表示
display-title = ディスプレイ { $identifier }
display-manufacturer = 製造元
display-product-code = 製品コード
display-model = モデル
display-physical-size = 物理サイズ
display-connection = 接続
display-manufacture-date = 製造日
displays-missing = ディスプレイが検出されません
settings-profile = 設定プロファイル
auto-switch-profiles = 自動で切り替え
add-profile = 新しいプロファイルを追加
import-profile = ファイルからプロファイルをインポート
create-profile = プロファイルを作成
name = 名前
profile-copy-from = 設定のコピー元:
create = 作成
cancel = キャンセル
close = 閉じる
save = 保存
default-profile = 既定
rename-profile = プロファイル名を変更
rename-profile-from = プロファイル <b>{ $old_name }</b> の新しい名前:
delete-profile = プロファイルを削除
edit-rules = ルールを編集
edit-rule = ルールを編集
remove-rule = ルールを削除
profile-rules = プロファイルルール
export-to-file = ファイルにエクスポート
profile-activation = 有効化条件
profile-hooks = フック
profile-activation-desc = 次の条件でプロファイル '{ $name }' を有効化:
any-rules-matched = 以下のいずれかのルールに一致したとき:
all-rules-matched = 以下のすべてのルールに一致したとき:
activation-settings-status =
    選択中の有効化設定は現在 <b>{ $matched ->
        [true] 一致しています
       *[false] 一致していません
    }</b>
activation-auto-switching-disabled = プロファイルの自動切り替えは現在無効になっています
profile-hook-command = プロファイル '{ $cmd }' が次の状態になったときにコマンドを実行:
profile-hook-activated = 有効化時:
profile-hook-deactivated = 無効化時:
profile-hook-note = 注: これらのコマンドは LACT デーモンによって root として実行されるため、デスクトップ環境へアクセスできません。そのため、グラフィカルアプリケーションを直接起動する用途には使用できません。
profile-rule-process-tab = プロセスが実行中
profile-rule-gamemode-tab = Gamemode が有効
profile-rule-process-name = プロセス名:
profile-rule-args-contain = 引数に含む文字列:
profile-rule-specific-process = 特定のプロセス指定:
theme = テーマ
theme-auto = 自動
preferences = 環境設定
ui = UI
daemon = デーモン
about = このアプリについて
color-scheme = 配色
color-scheme-auto = システム
color-scheme-light = ライト
color-scheme-dark = ダーク
crash-page-title = アプリケーションがクラッシュしました
exit = 終了
