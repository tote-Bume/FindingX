# Finding X · Zig 分支前端（TypeScript 7.0）

本目录是 `zig-proto` 分支的 **TypeScript 前端工程**，编译产物用于替换模块 `webroot/ui.js`
（以及后续把 `index.html` 内联脚本抽成 `app.js`）。

## 构建

需要 **TypeScript 7.0 的原生编译器 `tsgo`**（或兼容的 `tsc`）：

```powershell
# 方案 A：TypeScript 7.0 native preview（推荐）
#   npm pack @typescript/native-preview
#   解压后把 tsgo.exe 放进 PATH，或直接调用其绝对路径
tsgo -p tsconfig.json

# 方案 B：经典 tsc
tsc -p tsconfig.json
```

产物输出到 `dist/`，按模块对应：

| 源文件 | 产物 | 用途 |
|---|---|---|
| `src/ui.ts` | `dist/ui.js` | 替换 `webroot/ui.js`（共享行为） |
| `src/app.ts` | `dist/app.js` | 替换 `index.html` 的内联脚本 |

## 状态

- [x] 工程骨架（`tsconfig.json` / `package.json` / `src/types.ts`）
- [x] `ui.ts`（由 `webroot/ui.js` 1025 行迁移；Node 26 类型剥离加载验证通过，FX 导出 42 项）
- [x] `app.ts`（由 `index.html` 内联脚本 1109 行迁移；同一验证方式加载通过）
- [ ] `dist/` 产物（需要 TypeScript 7.0 的 `tsgo` 或 `tsc`）

> 注意：当前开发机没有 `tsgo`/`tsc` 且无网络。源码已按 TS 7 语法写完并通过
> Node 26 的 `--experimental-strip-types` 加载（语法层面无误），但**尚未做类型检查
> 与 emit**。把 `tsgo.exe`（或 `@typescript/native-preview` 的 tgz）放到 `D:\xiazai`
> 即可执行 `npm run build`，产物输出到 `dist/ui.js` 与 `dist/app.js`。
