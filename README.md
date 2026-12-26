# すいすい 0.1

Windows 10/11 (64ビット) 用の、見る・探す・開くだけの軽いファイラー。
ファイルの削除・移動・名前変更・保存の機能はなく、通信もしません。

| キー | |
|---|---|
| ↑↓ PageUp/Down Home/End | 選ぶ |
| Enter / ダブルクリック | 開く |
| スペース | 中をのぞく（画像・テキスト） |
| 文字を打つ / Ctrl+F | 名前で探す |
| Backspace, Alt+←→↑ | 戻る・進む・上へ |
| Ctrl+H | 隠しファイル |
| F5 | 読み直す |

## Windowsで自分でビルドする

Rust (https://rustup.rs) を入れて `cargo build --release`。
できたものは `target\release\suisui.exe`。
