# 补链证书（Let's Encrypt `YE` 代链条）

| 文件 | 主体 | 签发者 | 有效期至 | 来源 |
| --- | --- | --- | --- | --- |
| `intermediate-ye2.der` | `C=US, O=Let's Encrypt, CN=YE2` | `C=US, O=ISRG, CN=Root YE` | 2028-09-02 | `www.chgal.com` 叶子证书里 `Authority Information Access → CA Issuers` 指向的 `http://ye2.i.lencr.org/` |
| `root-ye-by-x2.der` | `C=US, O=ISRG, CN=Root YE` | `C=US, O=Internet Security Research Group, CN=ISRG Root X2` | 2032-09-02 | <https://letsencrypt.org/certificates/> 的 `certs/gen-y/` |
| `root-x2-by-x1.der` | `C=US, O=Internet Security Research Group, CN=ISRG Root X2` | `C=US, O=Internet Security Research Group, CN=ISRG Root X1` | 2032-09-02 | 同上 |

## 为什么必须随 crate 编译

Let's Encrypt 用 `YE2` 中间证书签发站点证书，这条链是
`站点证书 → YE2 → Root YE → ISRG Root X2 → ISRG Root X1`。
`Root YE` 尚未进入主要信任库；`YE2` 是中间证书，不能用作信任锚。官方页面说明
"Chains which terminate at Root YE or Root YR are not expected to work with any of the
major trust stores, as those roots have not yet been incorporated."

更关键的是：`www.chgal.com` 的 TLS 握手**只发送叶子证书**（`openssl s_client` 的
`Certificate chain` 段只有 1 条），连 `YE2` 都不发。浏览器和系统 TLS 栈会顺着叶子证书里的
`caIssuers` 地址去补链（AIA fetching），rustls 不做 AIA，因此只能对这类站点报
`UnknownIssuer`——尽管 Windows、Android、OpenSSL（带系统库 + AIA）都能正常访问。

这三张公开证书随 crate 编译，验证时只追加到候选中间链，不加入根信任库。
根信任库仍来自 Mozilla 与系统信任库；标准 `WebPkiServerVerifier` 完成链构建，
可以结束在已信任的 `ISRG Root X2` 或 `ISRG Root X1`。
主机名、签名、有效期和证书链约束均由标准验证器检查。中间证书不能独立成为信任锚，
对应回归和 `windows-strict-tls.md` 实测保存在资源搜索验证目录。

## 维护

`YE2` 的有效期到 2028-09-02，Let's Encrypt 轮换后需要按同样方式重新下载
（叶子证书的 AIA `caIssuers` 地址会指向新的中间证书文件名）。`Root YE` / `ISRG Root X2`
的交叉签名变体同样在 <https://letsencrypt.org/certificates/> 的 `certs/gen-y/` 下更新。
