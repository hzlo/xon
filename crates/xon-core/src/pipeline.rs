use std::{collections::HashMap, sync::OnceLock};

use crate::{
    mcp_wire::WirePipelineInput,
    model::{all_projects, AppConfig, CommandSpec, PipelineSpec, Project, StartRequest},
};

const PIPELINE_PS1: &str = include_str!("../../../src/utils/pipeline.ps1");

pub fn is_posix_path(path: &str) -> bool {
    let t = path.trim();
    t.starts_with('/') || t.starts_with('~')
}

pub fn is_abs_win_path(path: &str) -> bool {
    let t = path.trim();
    let bytes = t.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || t.starts_with(r"\\")
}

pub fn join_win_path(base_dir: &str, rel_path: &str) -> String {
    let base = base_dir.trim().trim_end_matches(['\\', '/']);
    let raw = rel_path.trim();
    if raw.is_empty() || raw == "." {
        return base.to_owned();
    }
    if is_abs_win_path(raw) {
        return raw.to_owned();
    }
    let cleaned = raw
        .trim_start_matches('.')
        .trim_start_matches(['\\', '/'])
        .replace('/', "\\");
    if base.is_empty() {
        cleaned
    } else {
        format!("{base}\\{cleaned}")
    }
}

pub fn join_posix_path(base_dir: &str, rel_path: &str) -> String {
    let base = base_dir.trim().trim_end_matches('/');
    let raw = rel_path.trim();
    if raw.is_empty() || raw == "." {
        return base.to_owned();
    }
    if is_posix_path(raw) {
        return raw.to_owned();
    }
    let cleaned = raw
        .trim_start_matches('.')
        .trim_start_matches(['\\', '/'])
        .replace('\\', "/");
    if base.is_empty() {
        cleaned
    } else {
        format!("{base}/{cleaned}")
    }
}

pub fn format_pipeline_summary(pipeline: &PipelineSpec) -> String {
    let img = pipeline.image_name.trim();
    let tag = if pipeline.image_tag.trim().is_empty() {
        "latest"
    } else {
        pipeline.image_tag.trim()
    };
    if img.is_empty() {
        return "docker build".into();
    }
    let base = if img.contains(':') {
        format!("docker: {img}")
    } else {
        format!("docker: {img}:{tag}")
    };
    let host = pipeline.ssh_host.trim();
    if host.is_empty() {
        base
    } else {
        format!("{base} @ {host}")
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 0x3f] as char);
        out.push(TABLE[(n >> 12) & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

fn pipeline_bootstrap_cmd() -> &'static str {
    static CMD: OnceLock<String> = OnceLock::new();
    CMD.get_or_init(|| {
        let normalized = PIPELINE_PS1.replace("\r\n", "\n");
        let trimmed = normalized.trim();
        let b64 = base64_encode(trimmed.as_bytes());
        format!(
            "& ([scriptblock]::Create([System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('{b64}'))))"
        )
    })
}

pub fn validate_env_keys(env: &HashMap<String, String>) -> Result<(), String> {
    let mut keys: Vec<_> = env.keys().map(|key| key.to_uppercase()).collect();
    keys.sort_unstable();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("Windows 环境变量名存在仅大小写不同的重复项".into());
    }
    Ok(())
}

pub fn build_pipeline_start_request(
    project: &Project,
    command: &CommandSpec,
) -> Result<StartRequest, String> {
    let pipe = command
        .pipeline
        .as_ref()
        .ok_or("流水线命令缺少 pipeline 配置")?;
    let proj_dir = project.dir.trim();
    let raw_repo = pipe.repo_dir.trim();
    let repo_dir = if raw_repo.is_empty() {
        proj_dir.to_owned()
    } else if is_posix_path(raw_repo) || is_abs_win_path(raw_repo) {
        raw_repo.to_owned()
    } else if is_posix_path(proj_dir) {
        join_posix_path(proj_dir, raw_repo)
    } else {
        join_win_path(proj_dir, raw_repo)
    };
    if repo_dir.is_empty() {
        return Err("流水线缺少远端代码仓库目录 (repoDir)".into());
    }
    if !is_posix_path(&repo_dir) {
        return Err(format!("远端仓库目录必须为 Linux 路径(以 / 或 ~ 开头): {repo_dir}"));
    }
    let ssh_host = if !pipe.ssh_host.trim().is_empty() {
        pipe.ssh_host.trim().to_owned()
    } else {
        project.ssh_host.trim().to_owned()
    };
    if ssh_host.is_empty() {
        return Err("流水线缺少远程 SSH 主机 (sshHost)".into());
    }
    if pipe.image_name.trim().is_empty() {
        return Err("流水线缺少镜像名称 (imageName)".into());
    }
    if pipe.dockerfile_path.trim().is_empty() {
        return Err("流水线缺少 Dockerfile 路径 (dockerfilePath)".into());
    }
    let remote_save_dir = if !pipe.remote_save_dir.trim().is_empty() {
        pipe.remote_save_dir.trim().to_owned()
    } else {
        project.remote_save_dir.trim().to_owned()
    };
    let remote_public_url = if !pipe.remote_public_url.trim().is_empty() {
        pipe.remote_public_url.trim().to_owned()
    } else {
        project.remote_public_url.trim().to_owned()
    };
    let git_tunnel = if !pipe.git_tunnel.trim().is_empty() {
        pipe.git_tunnel.trim().to_owned()
    } else {
        project.git_tunnel.trim().to_owned()
    };
    let image_tag = if pipe.image_tag.trim().is_empty() {
        "latest".to_owned()
    } else {
        pipe.image_tag.trim().to_owned()
    };
    let build_context = if pipe.build_context.trim().is_empty() {
        ".".to_owned()
    } else {
        pipe.build_context.trim().to_owned()
    };

    let mut env = command.env.clone();
    env.insert("XON_PIPE_REPO_DIR".into(), repo_dir);
    env.insert("XON_PIPE_GIT_URL".into(), pipe.git_url.trim().to_owned());
    env.insert("XON_PIPE_GIT_BRANCH".into(), pipe.git_branch.trim().to_owned());
    env.insert("XON_PIPE_IMAGE_NAME".into(), pipe.image_name.trim().to_owned());
    env.insert("XON_PIPE_IMAGE_TAG".into(), image_tag);
    env.insert("XON_PIPE_DOCKERFILE".into(), pipe.dockerfile_path.trim().to_owned());
    env.insert("XON_PIPE_CONTEXT".into(), build_context);
    env.insert("XON_PIPE_GIT_PULL".into(), if pipe.git_pull { "1" } else { "0" }.into());
    env.insert("XON_PIPE_EXPORT_TAR".into(), if pipe.export_tar { "1" } else { "0" }.into());
    env.insert("XON_PIPE_REMOTE_SAVE_DIR".into(), remote_save_dir);
    env.insert("XON_PIPE_REMOTE_PUBLIC_URL".into(), remote_public_url);
    env.insert("XON_PIPE_SSH_HOST".into(), ssh_host);
    env.insert("XON_PIPE_GIT_TUNNEL".into(), git_tunnel);
    env.insert("XON_PIPE_PRUNE".into(), if pipe.prune_after_build { "1" } else { "0" }.into());

    validate_env_keys(&env)?;
    Ok(StartRequest {
        project_id: project.id.clone(),
        command_id: command.id.clone(),
        command_name: command.name.clone(),
        cmd: pipeline_bootstrap_cmd().to_owned(),
        stop_cmd: String::new(),
        shell: "powershell".into(),
        cwd: String::new(),
        env,
        load_dot_env: false,
        notify_on_error: command.notify_on_error,
    })
}

pub fn saved_request(
    config: &AppConfig,
    project_id: &str,
    command_id: &str,
) -> Result<StartRequest, String> {
    let mut matches = all_projects(config).into_iter().filter(|p| p.id == project_id);
    let project = matches.next().ok_or("未找到已保存的项目")?;
    if matches.next().is_some() {
        return Err("配置含重复的项目 ID".into());
    }
    let mut matches = project.commands.iter().filter(|c| c.id == command_id);
    let command = matches.next().ok_or("未找到已保存的命令")?;
    if matches.next().is_some() {
        return Err("项目含重复的命令 ID".into());
    }
    if command.kind == "pipeline" || command.pipeline.is_some() {
        return build_pipeline_start_request(project, command);
    }
    if !matches!(command.kind.as_str(), "" | "service" | "task") {
        return Err(format!("不支持的命令类型: {}", command.kind));
    }
    if command.cmd.trim().is_empty() {
        return Err("命令内容为空".into());
    }
    let mut env = project.env.clone();
    for (k, v) in &command.env {
        env.insert(k.clone(), v.clone());
    }
    if !project.save_dir.is_empty() {
        env.entry("XON_SAVE_DIR".into())
            .or_insert_with(|| project.save_dir.clone());
    }
    validate_env_keys(&env)?;
    Ok(StartRequest {
        project_id: project.id.clone(),
        command_id: command.id.clone(),
        command_name: command.name.clone(),
        cmd: command.cmd.clone(),
        stop_cmd: command.stop_cmd.clone(),
        shell: command.shell.clone(),
        cwd: if command.cwd.is_empty() {
            project.dir.clone()
        } else {
            command.cwd.clone()
        },
        env,
        load_dot_env: project.load_dot_env,
        notify_on_error: command.notify_on_error,
    })
}

pub fn pipeline_from_input(
    input: Option<WirePipelineInput>,
    base: Option<&PipelineSpec>,
) -> PipelineSpec {
    let input = input.unwrap_or_default();
    let pick_str = |new: Option<String>, old: Option<&str>, default: &str| -> String {
        match new {
            Some(v) => v.trim().to_owned(),
            None => old.unwrap_or(default).to_owned(),
        }
    };
    let pick_bool = |new: Option<bool>, old: Option<bool>, default: bool| -> bool {
        new.unwrap_or_else(|| old.unwrap_or(default))
    };
    PipelineSpec {
        repo_dir: pick_str(input.repo_dir, base.map(|b| b.repo_dir.as_str()), ""),
        git_url: pick_str(input.git_url, base.map(|b| b.git_url.as_str()), ""),
        git_branch: pick_str(input.git_branch, base.map(|b| b.git_branch.as_str()), ""),
        image_name: pick_str(input.image_name, base.map(|b| b.image_name.as_str()), ""),
        image_tag: {
            let tag = pick_str(input.image_tag, base.map(|b| b.image_tag.as_str()), "latest");
            if tag.is_empty() {
                "latest".into()
            } else {
                tag
            }
        },
        dockerfile_path: pick_str(
            input.dockerfile_path,
            base.map(|b| b.dockerfile_path.as_str()),
            "",
        ),
        build_context: {
            let ctx = pick_str(input.build_context, base.map(|b| b.build_context.as_str()), ".");
            if ctx.is_empty() {
                ".".into()
            } else {
                ctx
            }
        },
        git_pull: pick_bool(input.git_pull, base.map(|b| b.git_pull), true),
        export_tar: pick_bool(input.export_tar, base.map(|b| b.export_tar), true),
        ssh_host: pick_str(input.ssh_host, base.map(|b| b.ssh_host.as_str()), ""),
        git_tunnel: pick_str(input.git_tunnel, base.map(|b| b.git_tunnel.as_str()), ""),
        remote_save_dir: pick_str(
            input.remote_save_dir,
            base.map(|b| b.remote_save_dir.as_str()),
            "",
        ),
        remote_public_url: pick_str(
            input.remote_public_url,
            base.map(|b| b.remote_public_url.as_str()),
            "",
        ),
        prune_after_build: pick_bool(
            input.prune_after_build,
            base.map(|b| b.prune_after_build),
            true,
        ),
    }
}

pub fn validate_command_spec(project: &Project, command: &CommandSpec) -> Result<(), String> {
    if command.name.trim().is_empty() {
        return Err("命令名称不能为空".into());
    }
    if command.kind == "pipeline" {
        build_pipeline_start_request(project, command).map(|_| ())
    } else {
        if !matches!(command.kind.as_str(), "" | "service" | "task") {
            return Err("kind 仅支持 service、task 或 pipeline".into());
        }
        if command.cmd.trim().is_empty() {
            return Err("命令内容不能为空".into());
        }
        if !matches!(command.shell.as_str(), "cmd" | "powershell") {
            return Err("shell 仅支持 cmd 或 powershell".into());
        }
        validate_env_keys(&command.env)
    }
}
