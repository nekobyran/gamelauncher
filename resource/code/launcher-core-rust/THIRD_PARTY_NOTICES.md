# Third-party notices

## 多览补充目录协议

- [Ringyuki/shionlib](https://github.com/Ringyuki/shionlib)，AGPL-3.0：查阅 `apps/web/app/features/search/search.use-cases.ts` 的游戏搜索契约。`duolan_catalogs.rs` 直接解析 `https://shionlib.com/zh/search?q=...` 返回的服务端游戏卡片，保留实际 `/zh/game/<id>` 链接。
- [cloudreve/frontend](https://github.com/cloudreve/frontend)：查阅 `src/api/share.ts`、`src/component/Pages/Shares/ShareList.tsx` 的公开分享列表契约，使用 `page_size=50`、`next_page_token` 请求参数与 `pagination.next_token` 响应字段。未复制其源码，仓库未标示许可证。

## SearchGal — `Moe-Sakura/SearchGal`

- Upstream: <https://github.com/Moe-Sakura/SearchGal>
- License: **GNU Affero General Public License v3.0 only** (`AGPL-3.0-only`), 版权归 SearchGal 所有
- Upstream license text: <https://github.com/Moe-Sakura/SearchGal/blob/main/LICENSE>
- Local upstream copy: `resource/code/galgame-search/SearchGal`（含 `LICENSE`，branch `main`，2026-10-15 拉取）

### 本仓库中源自 SearchGal 的部分

`src/resource_search/` 下的资源搜索聚合实现是 SearchGal 的平台适配层的 Rust 移植：

- `src/resource_search/sources/*.rs`：36 个上游平台适配器（34 个 gal 源 + 2 个补丁源）的请求目标、
  请求体、解析选择器，逐个对照上游 `src/platforms/gal/*.ts`、`src/platforms/patch/*.ts` 实现。
- `src/resource_search/sources/*.rs` 中的源描述符：源 id、名称、颜色标签、站点主页、启用/停用状态
  及其停用原因，取自上游 `src/platforms/gal/index.ts`、`src/platforms/patch/index.ts`。
- `src/resource_search/transport.rs` 中的 `USER_AGENT` 字符串与超时预算取自上游
  `src/utils/httpClient`。

### 分发要求

以 `AGPL-3.0-only` 分发本 crate 的任何构建产物时，必须一并提供：

1. AGPL-3.0 许可证全文；
2. 本 crate 及其中派生自 SearchGal 部分的完整对应源码；
3. 上述归属声明。

launcher 应用整体若链接本 crate，则该组合分发同样受 `AGPL-3.0-only` 约束。`Cargo.toml` 的
`license` 字段已按此更新。

## 资源库 catalog 的 DLsite 参考实现

`src/resource_catalog/` 不复制任何第三方源码，只借鉴其真实端点与字段名。以下两个项目被查阅：

### `BK927/dlsite-rs-next`

- Upstream: <https://github.com/BK927/dlsite-rs-next>
- License: **MIT**
- 借鉴文件与逻辑：`src/client/search/query.rs`（`/fsr/=` 搜索 URL 的路径段顺序：`language/jp`、
  `keyword/<text>`、`work_type_category[N]/game`、`order[N]/trend`、`per_page/N`、`page/N`）、
  `src/client/product/ajax.rs`（`/product/info/ajax?product_id=` 与 `/api/=/product.json?workno=`
  两种产品 JSON 的字段集合：`work_name`/`work_name_kana`/`alt_name`/`maker_name`/`image_main`/
  `regist_date`/`genres`）、`docs/dlsite_endpoint_inventory.md`（哪个端点承载哪类元数据的结论）。
- 本 crate 的差异：catalog 走站点自带的搜索接口 `/{site}/fsr/ajax/=/.../format 为 JSON`,
  用 `regex` 解析返回 HTML 里的结果卡片，而不是该库基于 `scraper` 的选择器实现；未引入其
  `tokio`/`reqwest`/`scraper` 依赖。

### `kernvoid/workers` — `dlsite-helper`

- Upstream: <https://github.com/kernvoid/workers>
- License: **Unlicense**（public domain）
- 借鉴文件：`dlsite-helper/README.md`（`api1`/`api2` 说明）与 `worker.js`。
- 借鉴逻辑：确认 `RJ`/`VJ`/`BJ`/`EJ` 前缀的产品码是 DLsite 官方 AJAX/JSON 接口的入参，
  以及 `/product/info/ajax` 与 `/api/=/product.json` 两个接口各自的字段职责。catalog 直接请求
  DLsite 官方端点，未使用该 Worker 或其代理。

### VNDB

- VNDB Kana API 官方文档：<https://api.vndb.org/kana#vn>（`POST /vn`，匿名可读；`filters`
  在关键词搜索时用 `["search","=","<text>"]`，不带 `filters` 即按 `id` 遍历整库；`results`
  上限 100，`page` 从 1 开始，响应 `more` 表示还有下一页）。
- 字段 `title`/`alttitle`/`aliases`/`image`/`developers`/`released`/`description`/`tags`
  均按官方文档的字段名请求，未做本地重命名。
