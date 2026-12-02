$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
if ([System.Environment]::OSVersion.Platform -eq [System.PlatformID]::Win32NT) {
    chcp 65001 | Out-Null
}

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$ESC = [char]27
function Write-Info([string]$Msg)  { Write-Host "$ESC[34m[INFO]$ESC[0m $Msg" }
function Write-Ok([string]$Msg)    { Write-Host "$ESC[32m[OK]$ESC[0m $Msg" }
function Write-Warn([string]$Msg)  { Write-Host "$ESC[33m[WARN]$ESC[0m $Msg" }
function Write-Err([string]$Msg)   { Write-Host "$ESC[31m[ERROR]$ESC[0m $Msg" }
function Write-Step([string]$Title) {
    Write-Host ""
    Write-Host "$ESC[36m========================================$ESC[0m"
    Write-Host "$ESC[36m  $Title$ESC[0m"
    Write-Host "$ESC[36m========================================$ESC[0m"
}

function Test-IsPosixPath([string]$Value) {
    if ([string]::IsNullOrWhiteSpace($Value)) { return $false }
    $t = $Value.Trim()
    return $t.StartsWith("/") -or $t.StartsWith("~")
}

function ConvertTo-BashSingleQuoted([string]$Value) {
    $q = "'" + '"' + "'" + '"' + "'"
    return "'" + ($Value -replace "'", $q) + "'"
}

function ConvertTo-BashPathExpr([string]$PathValue) {
    $t = $PathValue.Trim()
    if ($t -eq "~") {
        return '"$HOME"'
    }
    if ($t.StartsWith("~/")) {
        $rest = $t.Substring(2)
        return '"$HOME/"' + (ConvertTo-BashSingleQuoted $rest)
    }
    return (ConvertTo-BashSingleQuoted $t)
}

function Format-FileSize([long]$Bytes) {
    if ($Bytes -ge 1GB) { return "{0:N2} GB" -f ($Bytes / 1GB) }
    if ($Bytes -ge 1MB) { return "{0:N2} MB" -f ($Bytes / 1MB) }
    if ($Bytes -ge 1KB) { return "{0:N2} KB" -f ($Bytes / 1KB) }
    return "$Bytes B"
}

$RepoDir          = [string]$env:XON_PIPE_REPO_DIR
$GitUrl           = [string]$env:XON_PIPE_GIT_URL
$GitBranch        = [string]$env:XON_PIPE_GIT_BRANCH
$ImageName        = [string]$env:XON_PIPE_IMAGE_NAME
$ImageTag         = [string]$env:XON_PIPE_IMAGE_TAG
$DockerfilePath   = [string]$env:XON_PIPE_DOCKERFILE
$BuildContext     = [string]$env:XON_PIPE_CONTEXT
$EnableGitPull    = ($env:XON_PIPE_GIT_PULL -eq "1")
$EnableExport     = ($env:XON_PIPE_EXPORT_TAR -eq "1")
$RemoteSaveDir    = [string]$env:XON_PIPE_REMOTE_SAVE_DIR
$RemotePublicUrl  = [string]$env:XON_PIPE_REMOTE_PUBLIC_URL
$SshHost          = [string]$env:XON_PIPE_SSH_HOST
$GitTunnel        = [string]$env:XON_PIPE_GIT_TUNNEL
$EnablePrune      = ($env:XON_PIPE_PRUNE -eq "1")

if ([string]::IsNullOrWhiteSpace($ImageTag)) { $ImageTag = "latest" }
if ([string]::IsNullOrWhiteSpace($BuildContext)) { $BuildContext = "." }
$GitUrl = $GitUrl.Trim()
$GitBranch = $GitBranch.Trim()
$SshHost = $SshHost.Trim()
$GitTunnel = $GitTunnel.Trim()
$RemoteSaveDir = $RemoteSaveDir.Trim()
$RemotePublicUrl = $RemotePublicUrl.Trim().TrimEnd('/')

# 必须带 -n -T: XON 保持子进程 stdin 管道打开, 若 ssh.exe 继承打开的 stdin 会偶发阻塞等待通道 EOF
$SshCommonOpts = @(
    "-n", "-T",
    "-o", "BatchMode=yes",
    "-o", "ConnectTimeout=10",
    "-o", "ServerAliveInterval=15",
    "-o", "ServerAliveCountMax=3",
    "-o", "StrictHostKeyChecking=accept-new"
)

function Invoke-RemoteBash([string]$Cmd, [string]$ErrMsg, [string[]]$ExtraSshArgs = @()) {
    $normCmd = "set -eo pipefail`n" + ($Cmd -replace "`r`n", "`n")
    $b64 = [System.Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($normCmd))
    $remoteCmd = "echo $b64 | base64 -d | bash -l"
    & ssh @SshCommonOpts @ExtraSshArgs $SshHost $remoteCmd
    if ($LASTEXITCODE -ne 0) {
        throw $ErrMsg
    }
}

function Test-RemoteBash([string]$Cmd) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $normCmd = $Cmd -replace "`r`n", "`n"
        $b64 = [System.Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($normCmd))
        & ssh @SshCommonOpts $SshHost "echo $b64 | base64 -d | bash -l" | Out-Null
        return ($LASTEXITCODE -eq 0)
    }
    finally {
        $ErrorActionPreference = $prev
    }
}

function Invoke-RemoteQuiet([string]$Cmd) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $normCmd = $Cmd -replace "`r`n", "`n"
        $b64 = [System.Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($normCmd))
        return (& ssh @SshCommonOpts $SshHost "echo $b64 | base64 -d | bash -l" 2>$null)
    }
    finally {
        $ErrorActionPreference = $prev
    }
}

try {
    if ([string]::IsNullOrWhiteSpace($SshHost)) { throw "未配置远程 SSH 主机 (sshHost)" }
    if ([string]::IsNullOrWhiteSpace($RepoDir)) { throw "未配置远程代码仓库目录 (repoDir)" }
    if (-not (Test-IsPosixPath $RepoDir)) { throw "代码仓库目录必须为远程 Linux 路径(以 / 或 ~ 开头): $RepoDir" }
    if ([string]::IsNullOrWhiteSpace($ImageName)) { throw "未配置镜像名称 (imageName)" }
    if ([string]::IsNullOrWhiteSpace($DockerfilePath)) { throw "未配置 Dockerfile 路径" }

    $RepoDirNorm = if ($RepoDir.Trim() -eq "/") { "/" } else { $RepoDir.Trim().TrimEnd('/') }
    $RepoExpr = ConvertTo-BashPathExpr $RepoDirNorm
    $GitCheckExpr = if ($RepoDirNorm -eq "/") { "/.git" } else { "$RepoDirNorm/.git" }
    $GitExpr = ConvertTo-BashPathExpr $GitCheckExpr
    $FullImageTag = if ($ImageName -match ':') { $ImageName } else { "${ImageName}:${ImageTag}" }
    $BaseImageName = ($FullImageTag -split ':')[0]

    $TunnelSshArgs = @()
    $GitConfigFlags = ""
    if (-not [string]::IsNullOrWhiteSpace($GitTunnel)) {
        $entries = $GitTunnel -split '[,;\s]+' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
        $flagParts = @()
        foreach ($entry in $entries) {
            if ($entry -notmatch '^(\d+):([^:]+):(\d+)$') {
                throw "反向隧道格式无效: $entry (格式: remotePort:targetHost:targetPort)"
            }
            $lPort = $matches[1]
            $rHost = $matches[2]
            $rPort = $matches[3]
            if ($TunnelSshArgs.Count -eq 0) {
                $TunnelSshArgs += @("-o", "ExitOnForwardFailure=yes")
            }
            $TunnelSshArgs += @("-R", "$entry")
            $localUrl = "http://127.0.0.1:${lPort}/"
            $targetUrl = "http://${rHost}:${rPort}/"
            $flagParts += ("-c " + (ConvertTo-BashSingleQuoted "url.$localUrl.insteadOf=$targetUrl"))
            if ($rPort -eq "80") {
                $flagParts += ("-c " + (ConvertTo-BashSingleQuoted "url.$localUrl.insteadOf=http://$rHost/"))
            }
        }
        $GitConfigFlags = ($flagParts -join " ")
    }

    Write-Info "构建主机 (SSH): $SshHost"
    Write-Info "仓库目录: $RepoDirNorm"
    if (-not [string]::IsNullOrWhiteSpace($GitTunnel)) {
        Write-Info "Git 反向隧道: $GitTunnel"
    }
    Write-Info "目标镜像: $FullImageTag"

    $HasGitRepo = Test-RemoteBash ('test -d ' + $GitExpr)

    if (-not $HasGitRepo) {
        if (-not [string]::IsNullOrWhiteSpace($GitUrl)) {
            $NonEmptyCmd = 'test -e ' + $RepoExpr + ' && [ -n "$(ls -A ' + $RepoExpr + ' 2>/dev/null)" ]'
            if (Test-RemoteBash $NonEmptyCmd) {
                throw "远端目录已存在且非空(非 Git 仓库)，无法自动 clone: $RepoDirNorm"
            }
            Write-Step "Step 1: Git Clone ($SshHost)"
            Write-Info "正在克隆仓库: $GitUrl"
            $BranchArg = if (-not [string]::IsNullOrWhiteSpace($GitBranch)) { "-b $(ConvertTo-BashSingleQuoted $GitBranch) " } else { "" }
            $CloneBash = 'mkdir -p "$(dirname ' + $RepoExpr + ')" && git ' + $GitConfigFlags + ' clone ' + $BranchArg + (ConvertTo-BashSingleQuoted $GitUrl) + ' ' + $RepoExpr
            Invoke-RemoteBash $CloneBash "Git clone 失败，请检查仓库地址、分支、SSH 隧道与认证凭据" $TunnelSshArgs
            Write-Ok "Git clone 成功"
        }
        else {
            Invoke-RemoteBash ('test -d ' + $RepoExpr) "远端代码仓库目录不存在: $RepoDirNorm（可填写 Git 仓库地址以自动 clone）"
        }
    }
    elseif ((-not [string]::IsNullOrWhiteSpace($GitBranch)) -or $EnableGitPull) {
        Write-Step "Step 1: Git Sync ($SshHost)"
        if (-not [string]::IsNullOrWhiteSpace($GitBranch)) {
            $CurrBranchRaw = Invoke-RemoteQuiet ('cd ' + $RepoExpr + ' && git rev-parse --abbrev-ref HEAD')
            $CurrBranch = (($CurrBranchRaw -join "")).Trim()
            if ($CurrBranch -ne $GitBranch) {
                Write-Info "切换分支: $CurrBranch -> $GitBranch"
                $QBranch = ConvertTo-BashSingleQuoted $GitBranch
                $SwitchBash = "cd $RepoExpr && git $GitConfigFlags fetch origin $QBranch && (git checkout $QBranch || git checkout -b $QBranch origin/$QBranch)"
                Invoke-RemoteBash $SwitchBash "切换分支失败: $GitBranch" $TunnelSshArgs
            }
        }
        if ($EnableGitPull) {
            Write-Info "正在拉取最新代码..."
            $PullBash = if (-not [string]::IsNullOrWhiteSpace($GitBranch)) {
                "cd $RepoExpr && git $GitConfigFlags pull origin $(ConvertTo-BashSingleQuoted $GitBranch)"
            } else {
                "cd $RepoExpr && git $GitConfigFlags pull"
            }
            Invoke-RemoteBash $PullBash "Git pull 失败，请检查网络、反向隧道与分支状态" $TunnelSshArgs
            Write-Ok "Git pull 成功"
        }
    }

    $DockerNorm = $DockerfilePath.Trim() -replace '\\', '/'
    $ContextNorm = $BuildContext.Trim() -replace '\\', '/'
    $DockerArg = ConvertTo-BashPathExpr $DockerNorm
    $ContextArg = ConvertTo-BashPathExpr $ContextNorm

    $PreBuildCheck = "cd $RepoExpr && { [ ! -d .git ] || git log -1 --format='COMMIT:%h - %s (%ci)'; } && test -d $ContextArg && test -f $DockerArg"
    $CheckLines = Invoke-RemoteQuiet $PreBuildCheck
    $CheckExit = $LASTEXITCODE
    foreach ($line in $CheckLines) {
        if ($line -is [string] -and $line.StartsWith("COMMIT:")) {
            Write-Info ("当前 Commit: " + $line.Substring(7).Trim())
        }
    }
    if ($CheckExit -ne 0) {
        throw "Build context ($BuildContext) 或 Dockerfile ($DockerfilePath) 在远端不存在"
    }

    Write-Step "Step 2: Docker Build ($SshHost)"
    Write-Info "执行构建: docker build --progress=plain -t $FullImageTag -f $DockerNorm $ContextNorm"
    $BuildBash = "cd $RepoExpr && docker build --progress=plain -t $(ConvertTo-BashSingleQuoted $FullImageTag) -f $DockerArg $ContextArg"
    Invoke-RemoteBash $BuildBash "Docker build 失败"
    Write-Ok "Docker build 成功: $FullImageTag"

    $FinalRemoteTarFile = ""
    $FinalDownloadUrl = ""

    if ($EnableExport) {
        $EffectiveRemoteSaveDir = $RemoteSaveDir
        if ([string]::IsNullOrWhiteSpace($EffectiveRemoteSaveDir)) {
            throw "已勾选导出镜像，请填写远端导出目录 (remoteSaveDir)"
        }

        Write-Step "Step 3: Docker Save"
        $DateSuffix = Get-Date -Format "yyyyMMdd"
        $SafeBaseName = ($BaseImageName -replace '[\\/:*?"<>|]', '_')
        $TarFileName = "$SafeBaseName$DateSuffix.tar"

        $SaveDirNorm = $EffectiveRemoteSaveDir.TrimEnd('/')
        $TargetSaveDir = if ([string]::IsNullOrEmpty($SaveDirNorm)) { "/" } else { $SaveDirNorm }
        $RemoteTarFile = if ($TargetSaveDir -eq "/") { "/$TarFileName" } else { "$TargetSaveDir/$TarFileName" }
        $RemoteDirExpr = ConvertTo-BashPathExpr $TargetSaveDir
        $RemoteFileExpr = ConvertTo-BashPathExpr $RemoteTarFile

        Write-Info "正在保存镜像到远端: $RemoteTarFile"
        $SaveBash = "mkdir -p $RemoteDirExpr && docker save -o $RemoteFileExpr $(ConvertTo-BashSingleQuoted $FullImageTag) && chmod 644 $RemoteFileExpr"
        Invoke-RemoteBash $SaveBash "远端 docker save 失败"

        $SizeBytesRaw = (Invoke-RemoteQuiet "stat -c%s $RemoteFileExpr || wc -c < $RemoteFileExpr" | Select-Object -First 1)
        $FileSize = if ($SizeBytesRaw -match '^\d+$') { Format-FileSize ([long]$SizeBytesRaw) } else { "未知大小" }
        $FinalRemoteTarFile = "$RemoteTarFile ($FileSize)"
        Write-Ok "远端镜像产物: $FinalRemoteTarFile"
        if (-not [string]::IsNullOrWhiteSpace($RemotePublicUrl)) {
            $FinalDownloadUrl = "$RemotePublicUrl/$TarFileName"
            Write-Ok "下载地址: $FinalDownloadUrl"
        }
    }

    if ($EnablePrune) {
        Write-Step "Step 4: Remote Cleanup ($SshHost)"
        $PruneBash = 'docker image prune -f && (docker builder prune -f --reserved-space=4GB || docker builder prune -f --keep-storage=4GB || docker builder prune -f --filter "until=168h" || true) && echo "--- Disk Usage ---" && df -h /'
        Invoke-RemoteBash $PruneBash "远端清理缓存失败"
    }

    Write-Step "Build 完成"
    Write-Ok "镜像: $FullImageTag @ $SshHost"
    if (-not [string]::IsNullOrWhiteSpace($FinalRemoteTarFile)) {
        Write-Ok "远端文件: $FinalRemoteTarFile"
    }
    if (-not [string]::IsNullOrWhiteSpace($FinalDownloadUrl)) {
        Write-Ok "下载链接: $FinalDownloadUrl"
    }
    exit 0
}
catch {
    Write-Err $_.Exception.Message
    exit 1
}
