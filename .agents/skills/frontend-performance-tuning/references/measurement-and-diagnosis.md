# 計測と診断の手引き

## 計測条件をそろえる

- ビルド設定と起動方法を確認し、本番相当のビルドを使う。前後でブラウザと端末、画面サイズ、CPU・通信制限、拡張機能の状態、テストデータ、ログイン状態、操作順をそろえる。キャッシュを空にした初回とキャッシュが効く再訪は個別に比較する。短いラボ計測では同じ条件で繰り返し、中央値と最小・最大値を記録する。
- 既存のRUM（実ユーザー計測）やCrUX（Chrome UX Report）がある場合は、Core Web Vitalsの75パーセンタイルを端末区分ごとに確認する。対象URLのデータかオリジン全体の集計かを確認し、期間やデータの不足を記録する。実ユーザーデータは影響の把握に、ラボ計測は原因の再現と変更前後の比較に使う。[Web Vitals](https://web.dev/articles/vitals) · [PageSpeed Insightsの集計範囲](https://developers.google.com/speed/docs/insights/v5/about)

## 初期表示・操作応答・レイアウト

### 初期表示が遅い

1. PerformanceパネルでLCP要素を特定する。Networkパネルのウォーターフォールと照合して、HTML応答待ち、LCPリソースがある場合は取得開始までの待ちと取得時間、要素が描画されるまでの待ちを確認する。
2. 長い区間に対応する変更を選ぶ。画像の取得が遅ければHTMLから早く発見できるようにする、適切な寸法や形式で転送量を減らすなどを検討する。LCP画像は初期表示時に読み込む。描画が遅ければ、ブロックしているCSSやJavaScript、ハイドレーション、表示条件を確認し、後回しにできる処理を切り離す。HTML応答待ちが長ければSSR・APIの節へ進む。
3. 同じ条件でLCPと該当区間を比較する。変更後もLCP要素を確認し、取得開始や描画が早まったかを判断する。[LCPの最適化](https://web.dev/articles/optimize-lcp) · [Chrome DevTools Network](https://developer.chrome.com/docs/devtools/network/reference)

### 操作が重い

1. 対象操作を実際に実行し、Performanceパネルで入力からハンドラー開始、処理の実行、次の描画までを追う。MainトラックとBottom-upを使って、その区間を占める長いタスクや関数を確認する。ページ読み込み時のLighthouseのTBTはブロック時間の手掛かりとして使い、操作時の遅延は操作を含むトレースや実ユーザーのINPで確認する。
2. 大きなJSONの解析や長い同期ループがボトルネックなら、処理量や解析回数の削減、ブラウザが描画できるようなタスクの分割、Web Workerへの移動を検討する。Workerを選ぶ場合はデータの受け渡しも含めて比較する。レイアウトや描画が支配的なら、レイアウト計算を繰り返す処理や更新するDOMの範囲を確認する。
3. 同じ操作とデータで、長かった区間と操作の所要時間を再計測する。処理を分割した場合は、操作への応答と処理全体の完了時間を両方確認する。API結果を待つ操作では、結果が画面に反映されるまでの時間も個別に測る。[INPの最適化](https://web.dev/articles/optimize-inp) · [Chrome DevTools Performance](https://developer.chrome.com/docs/devtools/performance/overview)

### レイアウトがずれる

Performanceパネルでシフトが起きた時点とずれた要素を確認し、直前の画像・フォントの読み込みやDOM挿入を追う。原因に応じて画像や埋め込みの表示領域を先に確保するか、既に表示された要素を押し出す挿入方法を見直す。初期表示後も対象操作を再現し、該当シフトとCLSを確認する。[CLSの最適化](https://web.dev/articles/optimize-cls)

## 画面に直結するNode.jsのSSR・APIが遅い

1. ウォーターフォールから、表示や操作の完了を待たせているHTML・APIリクエストを特定する。最初のバイトまでの待ち、本文の転送、受信後の解析や描画を区別する。TTFBにはネットワークの往復も含まれるため、サーバー内の処理時間は既存のログ、トレース、利用できる場合は`Server-Timing`で確認する。リクエストIDや経路・時刻を照合し、SSRのレンダリング、データ取得、シリアライズのうち時間を消費している区間を調べる。[Chrome DevTools Network](https://developer.chrome.com/docs/devtools/network/reference) · [Server-Timing](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Server-Timing)
2. 対象ルートの実行環境を確認する。Node.jsのCPU処理が疑わしい場合は、対象リクエストを再現し、対象バージョンで利用できるCPUプロファイラー（例 `--cpu-prof`）で重い関数を特定する。複数リクエストにまたがる停滞は、CPU使用率と、`monitorEventLoopDelay`などで測ったイベントループ遅延を手掛かりにする。外部I/Oの待ちが長い場合は、依存先の処理時間と呼び出し順を追う。負荷をかける計測は、許可されたローカル環境または検証環境で行う。[Node.jsのCPUプロファイル](https://nodejs.org/api/cli.html#--cpu-prof) · [Node.jsの性能計測API](https://nodejs.org/api/perf_hooks.html#perf_hooksmonitoreventloopdelayoptions)
3. 根拠に応じて修正する。巨大なJSONが原因なら、既存のAPI契約を満たせる範囲で転送するデータや変換の回数を減らす。リクエスト経路の同期I/Oや長いループが原因なら、非同期I/Oへの切り替えや処理量の削減を検討する。直列の取得待ちが原因なら、データ依存関係を確認して、独立した取得の並行化や重複呼び出しの削減を検討する。
4. 同じ起動構成、データ、リクエストの組み合わせ、並行数、キャッシュ状態で再計測する。プロファイル採取と前後の応答時間計測は別の試行で行う。サーバー側で該当区間の時間とエラー、ブラウザ側で同じ画面や操作の指標を確認する。[Node.jsのイベントループと負荷の高い処理](https://nodejs.org/learn/asynchronous-work/dont-block-the-event-loop)

## メモリ使用量が増え続ける

1. 画面の開閉やルートの往復など、元の状態に戻せる再現操作を決める。初期化が落ち着いた時点、操作を一定回数繰り返した後、さらに同じ回数繰り返した後の3点で、同じ画面状態と同じ採取条件のヒープスナップショットを取る。Node.js側を調べる場合は、同じプロセスで同じリクエストを反復する。
2. Chrome DevToolsのMemoryパネルでスナップショットを比較し、両区間で増え続けるオブジェクトの数や保持サイズを確認する。Retainersで参照元をたどり、破棄済みDOM、解除されていないイベントリスナーや購読、期限や上限のないキャッシュなど、不要な参照が残る箇所を特定する。一時的な増加と期待されるキャッシュの増加は、反復後に解放されるか、上限で安定するかで見極める。
3. 保持の原因を修正し、同じ3点で保持量の増加が解消したか確認する。サーバーのヒープ採取には、停止やメモリ増加が許容されるローカル環境または検証環境を使う。計測ファイルを共有する場合は、認証情報や入力値などの扱いを確認する。[Chrome DevToolsのヒープ比較](https://developer.chrome.com/docs/devtools/memory-problems/heap-snapshots) · [Node.jsのヒープスナップショット](https://nodejs.org/learn/diagnostics/memory/using-heap-snapshot)

## 参考にした資料

伊藤康太『実践Node.js入門 ―基礎・開発・運用』第8章「アプリケーションの運用と改善」の8.3・8.4の読書ノートをもとに、本番相当の環境での再現、同期処理の調査、CPUプロファイリング、3点のヒープ比較をブラウザとNode.jsの診断に適用した。[技術評論社の書籍情報](https://gihyo.jp/book/2023/978-4-297-12956-9)
