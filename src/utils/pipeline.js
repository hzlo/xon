import PIPELINE_PS1_RAW from "./pipeline.ps1?raw";

// 跨平台容器远程构建流水线模块:
// - 统一通过 SSH 驱动远端 Docker 构建(兼容远端 Linux 服务器、云服务器及开启 sshd 的 WSL)
// - 支持配置 Git 反向隧道(ssh -R)，借用本机网络拉取公司内网 Git 仓库
// - 支持远端产物留存与公网/内网下载链接生成
// - 支持构建后自动清理悬空镜像与超限 BuildKit 缓存
// - 级联解析 Project 级与 Command 级构建参数

/** 校验是否为 Windows 绝对路径(盘符或 UNC 路径) */
export function isAbsoluteWinPath(p) {
  const s = (p || "").trim();
  return /^[a-zA-Z]:[\\/]/.test(s) || /^\\\\/.test(s);
}

/** 校验是否为远端 POSIX 路径(以 / 或 ~ 开头) */
export function isPosixPath(p) {
  const s = (p || "").trim();
  return s.startsWith("/") || s.startsWith("~");
}

/** 轻量拼接 Windows 路径,处理 ./ 前缀与斜杠归一化 */
export function joinWinPath(baseDir, relPath) {
  const base = (baseDir || "").trim().replace(/[\\/]+$/, "");
  const raw = (relPath || "").trim();
  if (!raw || raw === ".") return base;
  if (isAbsoluteWinPath(raw)) return raw;
  const cleaned = raw.replace(/^\.[\\/]+/, "").replace(/\//g, "\\");
  if (!base) return cleaned;
  return `${base}\\${cleaned}`;
}

/** 轻量拼接 POSIX 路径 */
export function joinPosixPath(baseDir, relPath) {
  const base = (baseDir || "").trim().replace(/\/+$/, "");
  const raw = (relPath || "").trim();
  if (!raw || raw === ".") return base;
  if (isPosixPath(raw)) return raw;
  const cleaned = raw.replace(/^\.[\\/]+/, "").replace(/\\/g, "/");
  if (!base) return cleaned;
  return `${base}/${cleaned}`;
}

/** 级联解析流水线最终生效参数: Command 覆盖 > Project 默认 */
export function resolvePipelineParams(project, command) {
  const pipe = command?.pipeline ?? {};
  const projDir = (project?.dir || "").trim();
  const rawRepo = (pipe.repoDir || "").trim();

  let repoDir = projDir;
  if (rawRepo) {
    if (isPosixPath(rawRepo) || isAbsoluteWinPath(rawRepo)) {
      repoDir = rawRepo;
    } else if (isPosixPath(projDir)) {
      repoDir = joinPosixPath(projDir, rawRepo);
    } else {
      repoDir = joinWinPath(projDir, rawRepo);
    }
  }

  const remoteSaveDir = (pipe.remoteSaveDir || "").trim() || (project?.remoteSaveDir || "").trim();
  const remotePublicUrl = (pipe.remotePublicUrl || "").trim() || (project?.remotePublicUrl || "").trim();
  const sshHost = (pipe.sshHost || "").trim() || (project?.sshHost || "").trim();
  const gitTunnel = (pipe.gitTunnel || "").trim() || (project?.gitTunnel || "").trim();
  const gitUrl = (pipe.gitUrl || "").trim();
  const gitBranch = (pipe.gitBranch || "").trim();
  const imageName = (pipe.imageName || "").trim();
  const imageTag = (pipe.imageTag || "").trim() || "latest";
  const dockerfilePath = (pipe.dockerfilePath || "").trim();
  const buildContext = (pipe.buildContext || "").trim() || ".";
  const gitPull = pipe.gitPull !== false;
  const exportTar = pipe.exportTar !== false;
  const pruneAfterBuild = pipe.pruneAfterBuild !== false;

  return {
    repoDir,
    gitUrl,
    gitBranch,
    remoteSaveDir,
    remotePublicUrl,
    sshHost,
    gitTunnel,
    imageName,
    imageTag,
    dockerfilePath,
    buildContext,
    gitPull,
    exportTar,
    pruneAfterBuild,
  };
}

/** 生成用于左侧列表与摘要展示的短文本 */
export function formatPipelineSummary(pipeline) {
  if (!pipeline) return "docker build";
  const img = (pipeline.imageName || "").trim();
  const tag = (pipeline.imageTag || "").trim() || "latest";
  if (!img) return "docker build";
  const base = img.includes(":") ? `docker: ${img}` : `docker: ${img}:${tag}`;
  const host = (pipeline.sshHost || "").trim();
  return host ? `${base} @ ${host}` : base;
}

/**
 * 自包含 SSH 远程容器构建 PowerShell 脚本(纯 UTF-8 逻辑,通过环境变量 XON_PIPE_* 接收参数)。
 * - 通过 OpenSSH (ssh.exe -n -T) 驱动远端构建节点,防止继承 XON 的持活 stdin 管道导致退出阻塞
 * - 支持按需启用 ssh -R 反向隧道并自动注入 git url.insteadOf,拉取本机可达的内网 Git
 * - 支持远端目录直接导出 .tar 并输出下载链接
 * - 支持构建后清理悬空镜像与超限 BuildKit 缓存
 */
export const PIPELINE_PS1 = PIPELINE_PS1_RAW.replace(/\r\n/g, "\n").trim();

function utf8ToBase64(str) {
  const bytes = new TextEncoder().encode(str);
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}

let cachedBootstrapCmd = null;
function getBootstrapCommand() {
  if (!cachedBootstrapCmd) {
    const b64 = utf8ToBase64(PIPELINE_PS1);
    cachedBootstrapCmd = `& ([scriptblock]::Create([System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('${b64}'))))`;
  }
  return cachedBootstrapCmd;
}

/** 构造用于提交给后端 start_process 的请求参数 */
export function buildPipelineStartPayload(project, command) {
  const p = resolvePipelineParams(project, command);
  const env = {
    ...(command?.env ?? {}),
    XON_PIPE_REPO_DIR: p.repoDir,
    XON_PIPE_GIT_URL: p.gitUrl,
    XON_PIPE_GIT_BRANCH: p.gitBranch,
    XON_PIPE_IMAGE_NAME: p.imageName,
    XON_PIPE_IMAGE_TAG: p.imageTag,
    XON_PIPE_DOCKERFILE: p.dockerfilePath,
    XON_PIPE_CONTEXT: p.buildContext,
    XON_PIPE_GIT_PULL: p.gitPull ? "1" : "0",
    XON_PIPE_EXPORT_TAR: p.exportTar ? "1" : "0",
    XON_PIPE_REMOTE_SAVE_DIR: p.remoteSaveDir,
    XON_PIPE_REMOTE_PUBLIC_URL: p.remotePublicUrl,
    XON_PIPE_SSH_HOST: p.sshHost,
    XON_PIPE_GIT_TUNNEL: p.gitTunnel,
    XON_PIPE_PRUNE: p.pruneAfterBuild ? "1" : "0",
  };
  return {
    cmd: getBootstrapCommand(),
    shell: "powershell",
    // 置空 cwd: 远程构建由 ssh.exe 驱动,不依赖本地仓库路径
    cwd: "",
    env,
  };
}
