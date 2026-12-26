# 天启部署与 Dex 配置指南

> 适用版本：当前工作区 `tianqi-gateway` / `tq` 0.1.0，Dex 2.46.x。
>
> 本文覆盖当前已经实现的 React 管理后台、Dex OIDC、PostgreSQL 身份存储、用户/角色/状态管理和审计查询。Anthropic Messages 数据面已开放，部署前另读[Messages 数据面契约](messages.md)；MCP 已开放只读 MVP，部署前另读[MCP 只读 MVP 契约](mcp.md)，但其写工具、上游凭证注入、Casbin、SCIM、KMS/Vault 尚未实现，不应视为已开放能力。

## 1. 部署形态

当前推荐拓扑：

```text
浏览器
   │ HTTPS
   ▼
gateway.example.com（Nginx）
   ├── /、/admin/*              → web/dist 中的 React SPA
   ├── /auth/*、/api/*、/docs/*  → tianqi-gateway 127.0.0.1:8080
   ├── /api-docs/*              → tianqi-gateway
   └── /v1/*                    → tianqi-gateway（仅 /v1/messages 已注册，其余返回 404）
                                      │
                                      ▼
                              tianqi PostgreSQL 数据库

tianqi-gateway ──HTTPS Discovery/Token──▶ dex.example.com/dex
                                              │
                                              ▼
                                    企业 OIDC IdP 与 Dex 数据库
```

关键约束：

- SPA 和网关生产上必须同源。Rust 二进制**不内嵌前端静态文件**，由 Nginx 或其他同源入口同时托管 `web/dist` 和反向代理 API。
- `tianqi-gateway` 只读取启动时工作目录下的 `config.toml`，不读取 `.env` 或 `TIANQI_*` 环境变量。
- PostgreSQL 是用户、角色、会话和审计的权威存储，最低版本为 **18**；网关启动时自动执行迁移。
- 网关与 Dex 的 `issuer`、`redirect_uri` 必须精确一致，路径和末尾 `/` 都不能随意改变。
- 当前登出只撤销网关会话，不注销 Dex 或上游企业 IdP，也不会把 ID Token 放进登出 URL。

示例域名如下，实施时全部替换为实际值：

| 名称 | 示例 |
|---|---|
| 管理产品外部地址 | `https://gateway.example.com` |
| Dex issuer | `https://dex.example.com/dex` |
| 网关回调 | `https://gateway.example.com/auth/callback` |
| Dex 连接器回调 | `https://dex.example.com/dex/callback` |
| 数据库 | `db.example.com:5432` |

## 2. 本地开发：启动完整登录流程

准备以下工具：

- Rust 1.95.0（含 `rustfmt`、`clippy`），由仓库 `rust-toolchain.toml` 固定。
- Node.js 22.12+ 与 pnpm 10+。
- 可用的 Docker 守护进程。

本地使用 Docker 启动 PostgreSQL 和 Dex 的 `mockCallback` 连接器。该连接器只用于联调，**不得用于生产**。

### 2.1 启动 PostgreSQL

```bash
docker run -d \
  --name tianqi-dev-pg \
  -e POSTGRES_USER=tianqi \
  -e POSTGRES_PASSWORD=tianqi \
  -e POSTGRES_DB=tianqi \
  -p 127.0.0.1:5432:5432 \
  postgres:18
```

若本机 5432 已占用，修改映射端口，并同步修改 `config.toml` 的 `database.url`。

### 2.2 配置本地 Dex

创建被 Git 忽略的目录和文件 `dev/dex.yaml`：

```bash
mkdir -p dev
```

写入：

```yaml
issuer: http://127.0.0.1:5556/dex

storage:
  type: sqlite3
  config:
    file: /tmp/dex-dev.db

web:
  http: 0.0.0.0:5556

oauth2:
  responseTypes: ["code"]
  grantTypes: ["authorization_code"]
  pkce:
    enforce: true
    codeChallengeMethodsSupported: ["S256"]

staticClients:
  - id: tianqi-local
    secret: local-dex-client-secret
    name: Tianqi Local Development
    redirectURIs:
      - http://127.0.0.1:5173/auth/callback

connectors:
  - type: mockCallback
    id: mock
    name: Mock

logger:
  level: info
```

启动 Dex：

```bash
docker run -d \
  --name tianqi-dev-dex \
  -p 127.0.0.1:5556:5556 \
  -v "$PWD/dev/dex.yaml:/etc/dex/config.yaml:ro" \
  ghcr.io/dexidp/dex:v2.46.1 \
  dex serve /etc/dex/config.yaml
```

挂载源必须是已存在文件的绝对路径。若 5556 已被其他服务占用，同时修改 Dex `issuer`、Docker 端口映射和 `config.toml` 的 `auth.issuer`，不能仅改其中一个。

检查 Discovery：

```bash
curl http://127.0.0.1:5556/dex/.well-known/openid-configuration
```

返回的 `issuer` 必须为 `http://127.0.0.1:5556/dex`，签名算法列表应包含 `RS256`。

### 2.3 启动网关和管理前端

```bash
cp config.example.toml config.toml
make web-install
cargo run
```

另开终端：

```bash
pnpm --dir web dev
```

开发服务器监听 `http://127.0.0.1:5173`，并将 `/api`、`/auth`、`/v1` 代理到 `127.0.0.1:9090`，因此用户控制台复制的 Messages 示例也使用当前页面同源地址。

### 2.4 初始化第一个平台管理员

`config.example.toml` 中的 `bootstrap_subject = "local-admin-sub"` 是占位值，不是 mock 用户的真实 subject。

1. 暂时保持占位值，访问 `http://127.0.0.1:5173/admin/overview`。
2. 按页面跳转完成 Dex mock 登录和授权。此时用户已建档但没有管理角色，会进入 `/console/models` 用户控制台；直接访问管理 API 返回 403 是预期行为。
3. 在同一浏览器访问 `http://127.0.0.1:5173/auth/session`，复制 JSON 中的 `user.subject`。
4. 将该值写入 `config.toml`：

   ```toml
   bootstrap_subject = "替换为 /auth/session 返回的 subject"
   ```

5. 重启 `cargo run`，再次登录。`/auth/session` 应包含：

   ```json
   {
     "user": {
       "roles": ["platform_admin"]
     }
   }
   ```

6. 打开 `http://127.0.0.1:5173/admin/users`，确认可以查看用户、角色和审计事件。

只有系统当前没有活跃平台管理员，且 `(issuer, subject)` 与配置完全匹配时，才会授予 `platform_admin`。生产完成初始化后建议移除 `bootstrap_subject` 并重启，避免未来异常状态下再次触发 bootstrap；同时应另行准备受控的 break-glass 运维流程。

本地停止环境：

```bash
docker rm -f tianqi-dev-dex tianqi-dev-pg
```

这会删除容器中的本地开发数据。

## 3. 生产构建

在构建机执行：

```bash
make web-install
make verify-all
cargo build --release --workspace --locked
pnpm --dir web build
```

主要产物：

| 产物 | 用途 |
|---|---|
| `target/release/tianqi-gateway` | 网关服务 |
| `target/release/tq` | 独立 CLI；当前 quota/recharge 仍是失败退出的占位命令，不是网关必需组件 |
| `web/dist/` | Nginx 托管的管理 SPA |
| `crates/tianqi-gateway/migrations/` | 构建时嵌入网关，启动时自动迁移；运行机不需要另行执行 SQL 文件 |

建议目录：

```text
/etc/tianqi/
├── config.toml
└── secrets/
    ├── database-url
    ├── dex-client-secret
    └── postgres-ca.crt

/opt/tianqi/
├── bin/tianqi-gateway
└── web/                 # web/dist 的全部内容
```

创建服务账户和目录：

```bash
sudo useradd --system --home /nonexistent --shell /usr/sbin/nologin tianqi
sudo install -d -m 0755 /opt/tianqi/bin /opt/tianqi/web
sudo install -d -m 0750 -o root -g tianqi /etc/tianqi /etc/tianqi/secrets
sudo install -m 0755 target/release/tianqi-gateway /opt/tianqi/bin/tianqi-gateway
sudo cp -a web/dist/. /opt/tianqi/web/
```

### 3.1 Docker 镜像

根目录 `Dockerfile` 使用多阶段构建，提供两个独立运行目标：

| 目标 | 内容 | 容器内地址 |
|---|---|---|
| `gateway`（默认） | release 网关二进制、CA 证书和健康检查工具；以 UID/GID `10001` 运行 | `0.0.0.0:9090`（由挂载配置决定） |
| `web` | `web/dist` 与 Nginx 同源入口；使用非 root 的 `nginx-unprivileged` 基础镜像 | `0.0.0.0:8080` |

构建镜像：

```bash
docker build --target gateway -t tianqi-gateway:local .
docker build --target web -t tianqi-web:local .
```

镜像不包含 `config.toml`、数据库 URL、Dex client secret 或 Channel 主密钥。先按第 5 节准备生产配置和 secret 文件，并为容器调整以下配置：

```toml
[server]
listen_addr = "0.0.0.0:9090"

[database]
url_file = "/run/secrets/tianqi-database-url"

[auth]
# issuer、client_id、public_origin、bootstrap_subject 等仍按实际环境填写。
client_secret_file = "/run/secrets/dex-client-secret"
# 填写 web 容器在 Docker 网络中的实际 IP；不能用 CIDR 或服务名。
trusted_proxies = ["REPLACE_WITH_NGINX_CONTAINER_IP"]

# 如需 Channel 凭证，另外挂载并配置：
# [credentials]
# master_key_file = "/run/secrets/tianqi-provider-master-key"
```

以下命令假设 `config.docker.toml` 和 `secrets/` 已存在且包含真实环境配置；挂载源必须使用已存在文件的绝对路径。示例只把 Nginx 的明文 HTTP 绑定到宿主机回环地址，外部仍应由 TLS Ingress/Nginx 提供 `auth.public_origin` 对应的 HTTPS 入口，不能把 8080 或 9090 直接暴露为生产明文服务。

```bash
docker network create tianqi

docker run -d \
  --name tianqi-gateway \
  --network tianqi \
  --network-alias gateway \
  --restart unless-stopped \
  --mount type=bind,src="$PWD/config.docker.toml",dst=/etc/tianqi/config.toml,readonly \
  --mount type=bind,src="$PWD/secrets/database-url",dst=/run/secrets/tianqi-database-url,readonly \
  --mount type=bind,src="$PWD/secrets/dex-client-secret",dst=/run/secrets/dex-client-secret,readonly \
  tianqi-gateway:local

docker run -d \
  --name tianqi-web \
  --network tianqi \
  --restart unless-stopped \
  -p 127.0.0.1:8080:8080 \
  tianqi-web:local
```

若使用 Docker 动态分配的 IP，首次启动时可暂时将 `trusted_proxies` 设为 `[]`，启动 web 后执行 `docker inspect -f '{{range.NetworkSettings.Networks}}{{.IPAddress}}{{end}}' tianqi-web` 获取地址，再写入配置并重启网关。生产验收前必须完成这一步；为空时网关不会信任 Nginx 传入的 `X-Forwarded-For`。有固定网络规划时，应改用预留子网和静态 web IP，避免容器重建后代理地址变化。

如需 Channel 主密钥，为网关增加 `--mount type=bind,src="$PWD/secrets/tianqi-provider-master-key",dst=/run/secrets/tianqi-provider-master-key,readonly`。挂载的配置和 secret 文件必须可由容器内 UID/GID `10001` 读取，但不应放宽为全局可读；由 root 拥有并设置 `0640`、组 ID `10001` 是一种可选方式。若数据库 URL 引用了 PostgreSQL CA 等其他文件，也要按 URL 中的容器内路径另行挂载。

`deploy/nginx.container.conf` 固定通过 `gateway:9090` 转发，因此网关容器必须加入同一用户自定义网络并具有 `gateway` 网络别名。该配置托管 SPA，同时转发认证、管理 API、文档、探针、`/v1/` 与 `/mcp/`；Messages SSE 已关闭代理响应缓冲。访问日志使用 `$uri`，不记录 URL 查询参数。若网关容器名称或端口发生变化，必须同步修改此配置，不能只修改 Docker 端口映射。

两个目标都配置了基于 `/healthz` 的容器健康检查。网关启动仍会先连接 PostgreSQL、执行迁移、初始化 Dex Discovery 并加载完整资产快照，任何一步失败都会退出，不会以匿名或降级模式启动。`readyz` 的既有快照语义保持不变。

## 4. 配置生产 Dex

### 4.1 准备数据库

建议 Dex 与天启使用不同数据库和不同数据库账户。Dex 会自动迁移，且其数据库中还包含签名密钥等敏感数据，必须限制网络与 ACL，并启用备份。

示例（密码仅为占位）：

```sql
CREATE USER dex WITH PASSWORD '替换为独立强密码';
CREATE DATABASE dex_db OWNER dex;

CREATE USER tianqi WITH PASSWORD '替换为另一独立强密码';
CREATE DATABASE tianqi OWNER tianqi;
```

当前网关启动时使用同一数据库账户执行迁移和业务读写，因此该账户需要迁移所需的建表/改表权限。不要给网关账户授予其他数据库的权限。

### 4.2 Dex 配置示例

以下配置展示 PostgreSQL 存储、企业 OIDC 连接器和天启机密客户端。将所有 `REPLACE_*` 替换为真实值，并将渲染后的文件限制为 Dex 服务账户可读。

```yaml
issuer: https://dex.example.com/dex

storage:
  type: postgres
  config:
    host: db.example.com
    port: 5432
    database: dex_db
    user: dex
    password: REPLACE_WITH_DEX_DATABASE_PASSWORD
    ssl:
      mode: verify-full
      caFile: /etc/dex/secrets/postgres-ca.crt

web:
  http: 127.0.0.1:5556

oauth2:
  responseTypes: ["code"]
  grantTypes: ["authorization_code"]
  pkce:
    enforce: true
    codeChallengeMethodsSupported: ["S256"]

staticClients:
  - id: tianqi-prod
    secret: REPLACE_WITH_TIANQI_CLIENT_SECRET
    name: Tianqi AI Gateway
    redirectURIs:
      - https://gateway.example.com/auth/callback

connectors:
  - type: oidc
    id: corporate
    name: Corporate IdP
    config:
      issuer: https://idp.example.com
      clientID: $CORPORATE_OIDC_CLIENT_ID
      clientSecret: $CORPORATE_OIDC_CLIENT_SECRET
      redirectURI: https://dex.example.com/dex/callback
      scopes:
        - profile
        - email
        - groups
      # 只有确认企业 IdP 的 groups 更新语义后才启用；组信息可能在下一次登录前保持旧值。
      insecureEnableGroups: true
      # 若 ID Token 缺少所需 claims，可按实际 IdP 能力启用：
      # getUserInfo: true
      # 非标准 claims 按实际字段映射，例如：
      # claimMapping:
      #   email: mail
      #   groups: roles

logger:
  level: info
```

注意事项：

- `clientID` / `clientSecret` 以 `$` 开头时由 Dex 从环境变量读取；这是 Dex 连接器的配置能力，不要据此假设天启的 TOML 也支持环境变量。
- 在企业 IdP 中为 Dex 注册 `https://dex.example.com/dex/callback`，在 Dex `staticClients` 中为天启注册 `https://gateway.example.com/auth/callback`，两者不能混用。
- 不建议开启 `insecureSkipEmailVerified`。用户主键使用 Dex 返回的 `(iss, sub)`，不使用邮箱。
- 天启只将 groups 作为用户资料展示，不会把 IdP 的 group/role claim 自动映射为管理角色。管理角色由本地平台管理员显式分配。
- Dex 的 PostgreSQL `ssl.mode` 默认严格程度以所用版本为准，生产应显式配置 CA 和证书校验。
- Dex 配置文件本身包含数据库密码和天启 client secret，应通过部署系统的 secret 渲染/挂载能力生成并限制权限，不能提交到仓库。
- Dex 由独立 Nginx/Ingress 以 `https://dex.example.com/dex` 对外提供 HTTPS。不要把明文 HTTP 的 5556 直接暴露到非回环网络。

更多字段以 [Dex OIDC 连接器](https://dexidp.io/docs/connectors/oidc/) 和 [Dex 存储配置](https://dexidp.io/docs/configuration/storage/) 为准。

## 5. 配置天启网关

### 5.1 写入 secret 文件

将以下内容分别写入 `/etc/tianqi/secrets/database-url` 和 `/etc/tianqi/secrets/dex-client-secret`，不要通过 shell 历史或进程参数传递真实值：

```text
postgres://tianqi:URL编码后的数据库密码@db.example.com:5432/tianqi?sslmode=verify-full&sslrootcert=%2Fetc%2Ftianqi%2Fsecrets%2Fpostgres-ca.crt
```

```text
与 Dex staticClients.secret 完全一致的随机客户端密钥
```

同时放入 PostgreSQL CA 文件，并设置权限：

```bash
sudo chown root:tianqi /etc/tianqi/secrets/*
sudo chmod 0640 /etc/tianqi/secrets/*
```

数据库密码和 `sslrootcert` 路径需要进行 URL 编码。secret 文件只去除末尾 CR/LF，不会去除空格。

### 5.2 创建 `/etc/tianqi/config.toml`

```toml
[server]
listen_addr = "127.0.0.1:8080"

[logging]
filter = "tianqi_gateway=info,tower_http=info"
format = "json"

[docs]
enabled = false

[database]
url_file = "/etc/tianqi/secrets/database-url"
max_connections = 10

[assets]
refresh_interval_seconds = 30
# A last-known-good asset snapshot fails closed after this limit.
max_staleness_seconds = 120

[auth]
issuer = "https://dex.example.com/dex"
client_id = "tianqi-prod"
client_secret_file = "/etc/tianqi/secrets/dex-client-secret"
public_origin = "https://gateway.example.com"
# Nginx 与网关同机时通常为 127.0.0.1；不同主机/容器时填写网关实际看到的代理 IP。
trusted_proxies = ["127.0.0.1"]
# 首次初始化时填入真实 subject；完成后建议移除此项。
bootstrap_subject = "REPLACE_WITH_INITIAL_ADMIN_SUBJECT"
session_idle_minutes = 30
session_absolute_hours = 8
cookie_secure = true

# 可选：数据库中 Channel API Key 的全局加密主密钥（32 字节 Base64 文本）。
# [credentials]
# master_key_file = "/etc/tianqi/secrets/tianqi-provider-master-key"
```

配置要点：

- `public_origin` 只能包含 scheme、host 和可选端口，不能带路径、查询参数或用户信息。
- `trusted_proxies` 是精确 IP 列表，不是 CIDR 或 DNS 名称。未列出的直接连接不会信任 `X-Forwarded-For`。
- 代理必须覆盖客户端传入的 `X-Forwarded-For`，不能在未知前缀后继续追加并把它当作真实客户端。
- `database.max_connections × 网关节点数` 必须小于 PostgreSQL 为该产品分配的连接预算。当前建议先单实例运行，多实例上线前另行验收。
- `assets.refresh_interval_seconds` 必须小于或等于 `assets.max_staleness_seconds`。初始完整快照加载失败会阻止启动；运行期数据库故障只保留仍在陈旧阈值内的上一良好快照，超限后就绪和数据面解析失败关闭。通知不承担跨实例可靠投递。
- 非回环部署必须提供 `database.url_file` 和 `auth.client_secret_file`，内联 secret 会阻止启动。
- 需要保存或使用 Channel API Key 时，先创建仅服务账户可读的全局主密钥文件（`openssl rand -base64 32`）并在 `[credentials]` 配置 `master_key_file`。每个 Channel 可保存多条带 label 的 API Key；凭证在管理后台填写，服务端加密后按 Channel 存入 PostgreSQL，新凭证绑定 Channel 名称、label 与 Origin，不回显；修改或轮换 Key 无需重启。修改 Provider Base URL Origin 前必须先禁用其所有 Channel 的启用凭证，Channel 切换到不同 Origin 的 Provider 前也必须先禁用该 Channel 的启用凭证，避免旧凭证被静默复用。主密钥仅支持启动时加载，修改或新增主密钥需重启；更换主密钥会使既有密文无法解密，需要重新录入 Channel API Key。当前尚未接入 KMS/Vault，主密钥文件与数据库备份必须分别保管。
- 升级时需删除旧的 `[provider_credentials.*]` 配置段（否则因未知字段启动失败）。`00007` 迁移会把每个 Provider 转换为同名默认 Channel，并把旧 Provider API Key 复制为该 Channel 的 `default` 凭证，保留旧绑定版本，因此无需仅因迁移重新录入；若同时更换了主密钥或绑定 Origin 不一致，仍需在管理后台重新录入。随后 `00009` 将唯一协议/Base URL 归并到 Provider；若同一 Provider 的历史 Channel 连接不一致，或 Provider 没有 Channel 可用于确定连接，迁移会失败，升级前必须先人工对齐这些定义。
- 缺少 `database`、`auth`、数据库连接失败、迁移失败或 Dex Discovery 失败都会阻止监听，不会退回匿名模式。
- 配置不支持热更新，修改后必须重启。

## 6. 配置 Nginx 同源入口

以下示例同时托管 SPA 和代理网关，并用 `$uri` 而非 `$request_uri` 或 `$request` 记录访问日志，避免把 OIDC `code`、`state` 和其他查询参数写入日志。

```nginx
log_format tianqi_access '$remote_addr - [$time_local] '
                         '"$request_method $uri $server_protocol" '
                         '$status $body_bytes_sent $request_time';

server {
    listen 443 ssl;
    server_name gateway.example.com;

    ssl_certificate     /etc/nginx/tls/gateway.example.com.crt;
    ssl_certificate_key /etc/nginx/tls/gateway.example.com.key;

    root /opt/tianqi/web;
    index index.html;
    access_log /var/log/nginx/tianqi-access.log tianqi_access;

    # 代理必须覆盖 X-Forwarded-For；Origin 保持浏览器原值。
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_http_version 1.1;

    location = /healthz { proxy_pass http://127.0.0.1:8080; }
    location = /readyz  { proxy_pass http://127.0.0.1:8080; }

    location ^~ /auth/      { proxy_pass http://127.0.0.1:8080; }
    location ^~ /api/       { proxy_pass http://127.0.0.1:8080; }
    location ^~ /api-docs/  { proxy_pass http://127.0.0.1:8080; }
    location = /docs        { proxy_pass http://127.0.0.1:8080; }
    location ^~ /docs/      { proxy_pass http://127.0.0.1:8080; }

    # 即使未来 SPA fallback 配置变化，数据面前缀也不能被返回 index.html。
    location ^~ /v1/        { proxy_pass http://127.0.0.1:8080; }

    location / {
        try_files $uri $uri/ /index.html;
    }
}
```

检查并重载：

```bash
sudo nginx -t
sudo systemctl reload nginx
```

生产还应配置：

- HTTPS HSTS、合适的 TLS 协议/套件和安全响应头。
- 按真实客户端 IP 的登录、回调和写操作限流；进程内限流不能代替多实例共享的边缘限制。
- 请求体上限、连接超时和上游连接数限制。
- 日志轮转与保留策略。Dex 和 Nginx 也不要使用会记录完整回调 URL 的默认 debug/access 格式。
- `/docs` 在 `docs.enabled=false` 时保持 404；若开启，仍要求管理会话。

## 7. 配置 systemd

创建 `/etc/systemd/system/tianqi-gateway.service`：

```ini
[Unit]
Description=Tianqi AI Gateway
Wants=network-online.target
After=network-online.target

[Service]
Type=simple
User=tianqi
Group=tianqi
WorkingDirectory=/etc/tianqi
ExecStart=/opt/tianqi/bin/tianqi-gateway
Restart=on-failure
RestartSec=5

NoNewPrivileges=true
PrivateTmp=true
ProtectHome=true
ProtectSystem=strict
ReadOnlyPaths=/etc/tianqi /opt/tianqi
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
```

启动并检查：

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now tianqi-gateway
sudo systemctl status tianqi-gateway
sudo journalctl -u tianqi-gateway --since "10 minutes ago"
```

如果 Dex 或 PostgreSQL 也在本机，可按实际单元名增加 `After=`，但不能仅依赖启动顺序代替连接失败处理。

## 8. 上线验收

### 8.1 服务与契约

```bash
curl https://gateway.example.com/healthz
curl https://gateway.example.com/readyz
curl -i https://gateway.example.com/api/admin/v1/overview
curl -i https://gateway.example.com/v1/chat/completions
curl https://dex.example.com/dex/.well-known/openid-configuration
```

预期：

- 两个探针可匿名访问；`readyz` 只反映进程是否进入停机阶段，**不代表数据库或 Dex 健康**。
- 匿名 overview 返回 JSON 401，不包含业务数据。
- `/v1/chat/completions` 当前返回 404，不是 SPA 的 `index.html`。
- Discovery 的 issuer 与 `auth.issuer` 完全一致，并声明 RS256。

### 8.2 初始化管理员与日常使用

1. 通过 `https://gateway.example.com/admin/overview` 完成企业 SSO。
2. 无角色时访问同源 `/auth/session`，取得真实 `user.subject`。
3. 将其设置为 `bootstrap_subject`，重启网关并重新登录。
4. 确认 `/auth/session` 包含 `platform_admin`，然后进入用户管理页：
   - 为另一名已登录用户分配 `viewer` 或 `platform_admin`。
   - 验证无管理角色用户进入用户控制台，且管理 API 返回 403。
   - 验证禁用用户后，其旧会话立即失效。
   - 验证最后一个平台管理员不能被禁用或降级。
5. 在审计页确认登录、首管理员、角色/状态变更和失败变更具有操作者、对象、结果及 `request_id`。
6. 初始化完成后移除 `bootstrap_subject` 并重启。
7. 验证登出后旧 Cookie 重放返回 401；注意 Dex/上游 IdP 的 SSO 会话仍可能有效，这是当前明确行为。

## 9. 升级、备份与故障处理

### 升级

1. 备份 `tianqi` 和 `dex_db` 数据库，并验证恢复流程。
2. 在构建环境执行 `make verify-all` 和 release 构建。
3. 审查新迁移与旧/新二进制兼容性，再替换二进制和 `web/dist`。
4. 重启网关，由启动流程自动执行迁移。
5. 完成匿名 401、SSO 登录、用户管理和登出回归。

当前没有自动数据库回滚流程。不要在未审查迁移兼容性的情况下直接降级二进制。

### 故障

| 现象 | 当前行为与处理 |
|---|---|
| PostgreSQL 不可用 | 启动失败；运行中身份/管理请求失败关闭。探针仍只表示进程状态。检查连接、ACL、迁移权限和连接池预算。 |
| Dex Discovery/Token 不可用 | 启动或登录失败，不建立会话。检查 issuer、网络、TLS、Dex 回调和客户端配置。 |
| 登录反复返回 401 | 检查预登录 Cookie、`state`、PKCE、RS256、系统时间、issuer/audience/azp、回调是否被跨浏览器或跨域打开。 |
| 所有用户共享限流桶 | 检查网关是否位于代理后，以及 `trusted_proxies` 是否准确；代理必须覆盖 `X-Forwarded-For`。 |
| 写操作返回 `csrf_rejected` | 检查浏览器 Origin 是否与 `auth.public_origin` 完全一致，代理不得改写 Origin。 |
| Dex 轮换签名密钥后登录失败 | 当前网关只在启动时刷新 Discovery/JWKS，重启网关后重试。 |
| 登出失败 | 存储失败返回 503 并保留 Cookie，可重试；成功后旧会话立即失效。 |
| 审计表持续增长 | 当前需由运维配置分区、归档和保留策略；过期登录事务只在后续登录操作时清理。 |

不要将 `RUST_LOG=debug`、Dex debug 日志或完整 URL 访问日志用于排查生产认证问题。网关自身只记录路由模板，不记录请求体、Cookie、Token、授权码或 URL 查询参数。

## 10. 上线前安全清单

- [ ] Dex 和网关均使用有效 HTTPS 证书，非回环不开放明文监听端口。
- [ ] Dex 使用 PostgreSQL 而非 SQLite，Dex/天启数据库账户隔离且已备份。
- [ ] Dex `staticClients.redirectURIs` 与网关回调精确匹配。
- [ ] `auth.issuer` 与 Discovery 完全相等，客户端只接受 RS256 和 S256。
- [ ] `database.url_file`、`auth.client_secret_file` 权限正确，未写入仓库或 shell 历史。
- [ ] `cookie_secure=true`，未启用任何匿名认证绕过。
- [ ] `trusted_proxies` 精确到实际代理 IP，代理覆盖 `X-Forwarded-For` 且不修改 Origin。
- [ ] Nginx/日志系统不记录完整 OIDC 回调 URL、Cookie 或 Token。
- [ ] 第一个平台管理员已验证，并按 break-glass 决策移除 `bootstrap_subject`。
- [ ] 最后一个平台管理员保护、禁用撤会话、角色变更撤会话和审计查询已验收。
- [ ] `docs.enabled=false`，或已确认文档也需要暴露并受管理会话保护。
- [ ] 已配置边缘限流、日志轮转、审计归档和数据库恢复演练。
- [ ] 已明确当前登出不注销 Dex/上游 IdP，Casbin 尚未开放；Messages 数据面已按 `docs/messages.md` 配置身份、组授权、模型定价和初始 CNY/USD 余额（micro 单位）；MCP 如需开放，已按 `docs/mcp.md` 配置策略、服务 Release 与只读 GET Operation，并确认没有依赖尚未实现的上游凭证注入或写工具。

## 参考

- [Dex 配置](https://dexidp.io/docs/configuration/)
- [Dex OIDC 连接器](https://dexidp.io/docs/connectors/oidc/)
- [Dex 存储配置](https://dexidp.io/docs/configuration/storage/)
- [Dex 2.46.1 Release](https://github.com/dexidp/dex/releases/tag/v2.46.1)
- [天启当前配置示例](../config.example.toml)
- [天启架构与约束](architecture.md)
