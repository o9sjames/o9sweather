# Kobo Clara Colour & 手機／iPad 桃園觀音・大園 未來七天天氣與雲圖看板

專為 **Kobo Clara Colour（6 吋 Kaleido 3 彩色電子書閱讀器）** 與 **手機 / iPad** 設計的響應式天氣網頁，聚焦**桃園市觀音區與大園區**，整合**中央氣象署開放資料 (CWA)** 與 **Open-Meteo**，透過 **GitHub Pages + GitHub Actions** 免費託管並自動定時更新。

## 功能特色
* **未來 7 天天氣預報**：包含每日天氣圖示、降雨機率、最高/最低溫長條圖、主風向旋轉箭頭與風速。
* **即時天氣與風場**：目前溫度、體感溫度、相對濕度、風向與風速。
* **衛星雲圖 / 雷達回波圖**：支援切換「雷達回波」、「可見光衛星雲圖」、「紅外線雲圖」，由 GitHub Actions 定時快取到同網域，徹底解決 Kobo 瀏覽器跨網域（CORS）與載入緩慢的問題。
* **雙顯示模式**：
  * **手機 / iPad**：直接開啟網址，顯示標準彩色卡片版面。
  * **Kobo Clara Colour**：網址加上 `?mode=eink`（或由 Kobo 瀏覽器自動偵測），切換為純白底、純黑字、2px 粗邊框、高對比色彩的電子紙最佳化模式。

## 部署到 GitHub Pages 步驟

1. 將此專案所有檔案上傳（Push）到你的 GitHub 倉庫（預設分支為 `main`）。
2. **設定氣象署 API 授權碼（Secrets）**：
   * 為了安全不把授權碼直接寫死在公開程式碼中，請到 GitHub 倉庫的 **Settings → Secrets and variables → Actions → New repository secret**：
     * **Name**：`CWA_API_KEY`
     * **Secret**：貼上你的中央氣象署授權碼
3. 前往 GitHub 倉庫的 **Settings → Pages**：
   * **Source**：選擇 `Deploy from a branch`
   * **Branch**：選擇 `main`，資料夾選擇 `/docs`，點擊 **Save**。
4. 前往 GitHub 倉庫的 **Actions** 分頁：
   * 確認 Workflow 權限有開啟寫入（若失敗可到 **Settings → Actions → General → Workflow permissions** 選擇 `Read and write permissions`）。
   * 之後每 30 分鐘會自動執行 `Update Weather and Cloud Maps` 更新天氣與雲圖，你也可以隨時點選 `Run workflow` 手動觸發一次。
5. 取得網址：
   * **手機 / iPad 觀看**：`https://<你的GitHub帳號>.github.io/<倉庫名稱>/`
   * **Kobo Clara Colour 觀看**：`https://<你的GitHub帳號>.github.io/<倉庫名稱>/?mode=eink`

## 專案結構
* `docs/index.html`：響應式天氣與雲圖網頁（採 Kobo 相容 ES5 語法與 Inline SVG）。
* `Cargo.toml` & `src/main.rs`：Rust 後端更新程式，向中央氣象署開放資料 (CWA) 與 Open-Meteo 抓取觀音、大園 7 日預報與即時觀測，並下載最新雷達與衛星雲圖。
* `.github/workflows/update-weather.yml`：每 30 分鐘透過 Rust 自動更新圖資與數據的 GitHub Actions 排程。
