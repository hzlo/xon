use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    component::input::{InputState, TextareaState},
    AppContext as _, Context, Entity, PathPromptOptions, Window,
};
use xon_core::{
    all_projects, command_key,
    config::{export_config, import_config},
    effective_cwd, gen_id, guess_ports_from_cmd, is_pipeline_command, is_task_command,
    locate_command, merged_env,
    model::{
        AuthorizedCommand, CommandSpec, PipelineSpec, Project, Scenario, ScenarioItem, StartRequest,
    },
    pipeline::{build_pipeline_start_request, format_pipeline_summary},
};

use crate::{
    state::{
        ConfirmAction, EditKind, EditModalState, EditMode, GrantsModalState, PortModalState,
        ScenarioModalState, TabItem, XonApp, run_on_tokio,
    },
    theme::THEME_PRESETS,
};

#[derive(Clone)]
pub struct PaletteActionItem {
    pub badge: &'static str,
    pub title: String,
    pub subtitle: String,
    pub kind: PaletteActionKind,
}

#[derive(Clone)]
pub enum PaletteActionKind {
    ToggleCommand(String, String),
    RunScenario(String),
    SwitchTheme(&'static str),
    ToggleAggregate,
    ToggleDrawer,
    OpenPorts,
    OpenMcp,
    OpenSettings,
    StopAll,
}

impl XonApp {
    pub fn export_config_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = PathBuf::from(".");
        let rx = cx.prompt_for_new_path(&dir, Some("xon-config.json"));
        let config = self.config.clone();
        let wh = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let res = export_config(&path, &config);
                let _ = cx.update_window(wh, |_, window, cx| {
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(()) => app.notify("配置已导出", Some(window), cx),
                        Err(e) => app.notify_err(e, Some(window), cx),
                    });
                });
            }
        })
        .detach();
    }

    pub fn import_config_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择配置文件".into()),
        });
        let wh = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let res = import_config(&path);
                    let _ = cx.update_window(wh, |_, window, cx| {
                        let _ = this.update(cx, |app, cx| match res {
                            Ok(cfg) => {
                                app.config = cfg;
                                app.load_error = None;
                                app.apply_settings_to_theme(cx);
                                app.persist_config(cx);
                                app.notify("配置已导入", Some(window), cx);
                            }
                            Err(e) => app.notify_err(e, Some(window), cx),
                        });
                    });
                }
            }
        })
        .detach();
    }

    pub fn pick_folder_for_input(
        &mut self,
        target: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择目录".into()),
        });
        let wh = window.window_handle();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let s = path.to_string_lossy().to_string();
                    let _ = cx.update_window(wh, |_, window, cx| {
                        target.update(cx, |inp, cx| inp.set_value(s, window, cx));
                    });
                }
            }
        })
        .detach();
    }

    pub fn select_first_command(&mut self, cx: &mut Context<Self>) {
        let first = all_projects(&self.config)
            .into_iter()
            .find_map(|p| p.commands.first().map(|c| (p.id.clone(), c.id.clone())));
        if let Some((pid, cid)) = first {
            self.select_command(&pid, &cid, cx);
        }
    }

    pub fn select_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let key = command_key(project_id, command_id);
        if !self.open_tabs.iter().any(|t| t.key == key) {
            if let Some((_, cmd)) = locate_command(&self.config, project_id, command_id) {
                self.open_tabs.push(TabItem {
                    key: key.clone(),
                    name: cmd.name.clone(),
                });
            }
        }
        self.aggregate_mode = false;
        self.selected_key = Some(key);
        self.recompute_filtered();
        self.scroll_to_bottom_if_auto();
        cx.notify();
    }

    pub fn close_tab(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(idx) = self.open_tabs.iter().position(|t| t.key == key) else {
            return;
        };
        self.open_tabs.remove(idx);
        if self.selected_key.as_deref() == Some(key) {
            self.selected_key = if self.open_tabs.is_empty() {
                None
            } else {
                Some(self.open_tabs[idx.min(self.open_tabs.len() - 1)].key.clone())
            };
            self.recompute_filtered();
        }
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, key: &str, cx: &mut Context<Self>) {
        self.open_tabs.retain(|t| t.key == key);
        self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
        self.recompute_filtered();
        cx.notify();
    }

    pub fn close_tabs_left(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(idx) = self.open_tabs.iter().position(|t| t.key == key) {
            self.open_tabs.drain(0..idx);
            if !self
                .open_tabs
                .iter()
                .any(|t| Some(&t.key) == self.selected_key.as_ref())
            {
                self.selected_key = Some(key.to_owned());
                self.recompute_filtered();
            }
            cx.notify();
        }
    }

    pub fn close_tabs_right(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(idx) = self.open_tabs.iter().position(|t| t.key == key) {
            self.open_tabs.truncate(idx + 1);
            if !self
                .open_tabs
                .iter()
                .any(|t| Some(&t.key) == self.selected_key.as_ref())
            {
                self.selected_key = Some(key.to_owned());
                self.recompute_filtered();
            }
            cx.notify();
        }
    }

    pub fn close_exited_tabs(&mut self, cx: &mut Context<Self>) {
        let running = &self.running_by_key;
        self.open_tabs.retain(|t| running.contains_key(&t.key));
        if !self
            .open_tabs
            .iter()
            .any(|t| Some(&t.key) == self.selected_key.as_ref())
        {
            self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
            self.recompute_filtered();
        }
        cx.notify();
    }

    pub fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        self.open_tabs.clear();
        self.selected_key = None;
        self.filtered_indices.clear();
        cx.notify();
    }

    pub fn ports_for_key(&self, key: &str, cmd_text: &str) -> Vec<(u16, bool)> {
        if let Some(run) = self.running_by_key.get(key) {
            if let Some(live) = self.ports_by_run_id.get(&run.run_id) {
                if !live.is_empty() {
                    return live.iter().map(|&p| (p, true)).collect();
                }
            }
        }
        guess_ports_from_cmd(cmd_text)
            .into_iter()
            .map(|p| (p, false))
            .collect()
    }

    pub fn start_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let Some((project, cmd)) = locate_command(&self.config, project_id, command_id) else {
            return;
        };
        let key = command_key(project_id, command_id);
        if self.running_by_key.contains_key(&key) {
            return;
        }
        let req = if is_pipeline_command(cmd) {
            match build_pipeline_start_request(project, cmd) {
                Ok(r) => r,
                Err(e) => {
                    self.push_sys_line(&key, format!("参数校验失败: {e}"), false);
                    self.status_toast = Some(e);
                    self.select_command(project_id, command_id, cx);
                    return;
                }
            }
        } else {
            StartRequest {
                project_id: project.id.clone(),
                command_id: cmd.id.clone(),
                command_name: cmd.name.clone(),
                cmd: cmd.cmd.clone(),
                stop_cmd: cmd.stop_cmd.clone(),
                shell: cmd.shell.clone(),
                cwd: effective_cwd(project, cmd),
                env: merged_env(project, cmd),
                load_dot_env: project.load_dot_env,
                notify_on_error: cmd.notify_on_error,
            }
        };

        let _guard = self.tokio_rt.enter();
        match self.proc_mgr.start_process(req) {
            Ok(_) => {
                self.select_command(project_id, command_id, cx);
                self.status_toast = None;
            }
            Err(e) => {
                self.push_sys_line(&key, format!("启动失败: {e}"), false);
                self.status_toast = Some(e);
                self.recompute_filtered();
            }
        }
        cx.notify();
    }

    pub fn stop_command(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(run) = self.running_by_key.get(key).cloned() else {
            return;
        };
        self.manual_stop_keys.insert(key.to_owned());
        let mgr = Arc::clone(&self.proc_mgr);
        let rx = run_on_tokio(&self.tokio_rt, async move {
            mgr.stop_process(&run.run_id).await
        });
        let key_owned = key.to_owned();
        cx.spawn(async move |this, cx| {
            if let Ok(Err(e)) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.push_sys_line(&key_owned, format!("停止失败: {e}"), false);
                    app.status_toast = Some(e);
                    app.recompute_filtered();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn restart_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let key = command_key(project_id, command_id);
        let pid = project_id.to_owned();
        let cid = command_id.to_owned();
        if let Some(run) = self.running_by_key.get(&key).cloned() {
            self.manual_stop_keys.insert(key);
            let mgr = Arc::clone(&self.proc_mgr);
            let rx = run_on_tokio(&self.tokio_rt, async move {
                mgr.stop_and_wait_exit(&run.run_id, |_| true).await
            });
            cx.spawn(async move |this, cx| {
                let _ = rx.await;
                let _ = this.update(cx, |app, cx| {
                    app.start_command(&pid, &cid, cx);
                });
            })
            .detach();
        } else {
            self.start_command(&pid, &cid, cx);
        }
    }

    pub fn start_project_all(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let cmds: Vec<String> = self
            .all_projects_list()
            .into_iter()
            .find(|p| p.id == project_id)
            .map(|p| {
                p.commands
                    .into_iter()
                    .filter(|c| !is_task_command(c))
                    .map(|c| c.id)
                    .collect()
            })
            .unwrap_or_default();
        for cid in cmds {
            self.start_command(project_id, &cid, cx);
        }
    }

    pub fn stop_project_all(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .running_by_key
            .keys()
            .filter(|k| k.starts_with(&format!("{project_id}::")))
            .cloned()
            .collect();
        for k in keys {
            self.stop_command(&k, cx);
        }
    }

    pub fn stop_all_running(&mut self, cx: &mut Context<Self>) {
        self.running_menu_open = false;
        self.mcp_ctrl.cancel_all_scenarios();
        for k in self.running_by_key.keys() {
            self.manual_stop_keys.insert(k.clone());
        }
        for gen in self.scenario_gens.values_mut() {
            *gen = gen.wrapping_add(1);
        }
        self.active_scenarios.clear();
        let mgr = Arc::clone(&self.proc_mgr);
        let rx = run_on_tokio(&self.tokio_rt, async move {
            mgr.stop_all_processes().await
        });
        cx.spawn(async move |this, cx| {
            let _ = rx.await;
            let _ = this.update(cx, |app, cx| {
                app.status_toast = Some("已停止全部服务".into());
                cx.notify();
            });
        })
        .detach();
    }

    pub fn send_stdin_current(&mut self, cx: &mut Context<Self>) {
        let Some(key) = &self.selected_key else {
            return;
        };
        let Some(run) = self.running_by_key.get(key).cloned() else {
            return;
        };
        let text = self.stdin_input.read(cx).value().to_string();
        if text.is_empty() {
            return;
        }
        let mgr = Arc::clone(&self.proc_mgr);
        let key_owned = key.clone();
        let echo = text.clone();
        let rx = run_on_tokio(&self.tokio_rt, async move {
            mgr.send_input(run.pid, text).await
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |app, cx| match res {
                    Ok(()) => {
                        app.push_sys_line(&key_owned, format!("stdin > {echo}"), true);
                        app.recompute_filtered();
                        app.scroll_to_bottom_if_auto();
                        cx.notify();
                    }
                    Err(e) => {
                        app.status_toast = Some(e);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// 方案编排：支持延时 + wait_for (port:8080 / regex:关键字) 就绪等待
    pub fn run_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        let Some(scenario) = self
            .config
            .scenarios
            .iter()
            .find(|s| s.id == scenario_id)
            .cloned()
        else {
            return;
        };
        if scenario.items.is_empty() {
            self.status_toast = Some(format!("方案「{}」为空", scenario.name));
            cx.notify();
            return;
        }
        let gen = self
            .scenario_gens
            .entry(scenario_id.to_owned())
            .and_modify(|g| *g = g.wrapping_add(1))
            .or_insert(1);
        let cur_gen = *gen;
        self.active_scenarios.insert(scenario_id.to_owned());

        let sid = scenario_id.to_owned();
        let items = scenario.items;
        let mgr = Arc::clone(&self.proc_mgr);
        let rt = Arc::clone(&self.tokio_rt);

        cx.spawn(async move |this, cx| {
            let mut prev_wait: Option<(String, String)> = None;
            let mut started_any = false;
            for item in items {
                let is_cur = this
                    .read_with(cx, |app, _| app.scenario_gens.get(&sid).copied() == Some(cur_gen))
                    .unwrap_or(false);
                if !is_cur {
                    return;
                }

                // 等待上一项就绪条件（最多 30 秒）
                if let Some((prev_key, rule)) = prev_wait.take() {
                    let rule_trim = rule.trim().to_owned();
                    if !rule_trim.is_empty() {
                        for _ in 0..60 {
                            let still = this
                                .read_with(cx, |app, _| {
                                    app.scenario_gens.get(&sid).copied() == Some(cur_gen)
                                })
                                .unwrap_or(false);
                            if !still {
                                return;
                            }
                            let ready = if let Some(port_s) = rule_trim.strip_prefix("port:") {
                                if let Ok(p) = port_s.trim().parse::<u16>() {
                                    let m = Arc::clone(&mgr);
                                    let rx = run_on_tokio(&rt, async move {
                                        m.inspect_port(p)
                                            .map(|v| !v.is_empty())
                                            .unwrap_or(false)
                                    });
                                    rx.await.unwrap_or(false)
                                } else {
                                    true
                                }
                            } else if let Some(kw) = rule_trim.strip_prefix("regex:") {
                                let kw_l = kw.trim().to_ascii_lowercase();
                                this.read_with(cx, |app, _| {
                                    app.logs_by_key.get(&prev_key).is_some_and(|buf| {
                                        buf.iter().rev().take(80).any(|e| {
                                            e.parsed.plain.to_ascii_lowercase().contains(&kw_l)
                                        })
                                    })
                                })
                                .unwrap_or(false)
                            } else {
                                true
                            };
                            if ready {
                                break;
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(500))
                                .await;
                        }
                    }
                }

                if item.delay_seconds > 0 {
                    cx.background_executor()
                        .timer(Duration::from_secs(u64::from(item.delay_seconds)))
                        .await;
                } else if started_any {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                }

                let ok = this.update(cx, |app, cx| {
                    if app.scenario_gens.get(&sid).copied() == Some(cur_gen) {
                        app.start_command(&item.project_id, &item.command_id, cx);
                    }
                });
                if ok.is_err() {
                    return;
                }

                let item_key = command_key(&item.project_id, &item.command_id);
                let eff_wait = if !item.wait_for.trim().is_empty() {
                    item.wait_for.clone()
                } else {
                    this.read_with(cx, |app, _| {
                        locate_command(&app.config, &item.project_id, &item.command_id)
                            .map(|(_, c)| c.ready_rule.clone())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default()
                };
                if !eff_wait.trim().is_empty() {
                    prev_wait = Some((item_key, eff_wait));
                }
                started_any = true;
            }
            let _ = this.update(cx, |app, cx| {
                if app.scenario_gens.get(&sid).copied() == Some(cur_gen) {
                    app.active_scenarios.remove(&sid);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn stop_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        if let Some(g) = self.scenario_gens.get_mut(scenario_id) {
            *g = g.wrapping_add(1);
        }
        self.active_scenarios.remove(scenario_id);
        let items = self
            .config
            .scenarios
            .iter()
            .find(|s| s.id == scenario_id)
            .map(|s| s.items.clone())
            .unwrap_or_default();
        for it in items {
            let key = command_key(&it.project_id, &it.command_id);
            if self.running_by_key.contains_key(&key) {
                self.stop_command(&key, cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_collapse_all(&mut self, cx: &mut Context<Self>) {
        self.all_collapsed = !self.all_collapsed;
        let collapsed = self.all_collapsed;
        for p in &mut self.config.projects {
            p.collapsed = collapsed;
        }
        self.persist_config(cx);
    }

    pub fn toggle_project_collapsed(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == project_id) {
            p.collapsed = !p.collapsed;
            self.persist_config(cx);
        }
    }

    pub fn move_project(&mut self, project_id: &str, delta: isize, cx: &mut Context<Self>) {
        if let Some(idx) = self.config.projects.iter().position(|p| p.id == project_id) {
            let next = (idx as isize + delta)
                .clamp(0, (self.config.projects.len().saturating_sub(1)) as isize)
                as usize;
            if next != idx {
                let item = self.config.projects.remove(idx);
                self.config.projects.insert(next, item);
                self.persist_config(cx);
            }
        }
    }

    pub fn move_command(
        &mut self,
        project_id: &str,
        command_id: &str,
        delta: isize,
        to_top: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == project_id) {
            if let Some(idx) = p.commands.iter().position(|c| c.id == command_id) {
                let next = if to_top {
                    0
                } else {
                    (idx as isize + delta)
                        .clamp(0, (p.commands.len().saturating_sub(1)) as isize)
                        as usize
                };
                if next != idx {
                    let cmd = p.commands.remove(idx);
                    p.commands.insert(next, cmd);
                    self.persist_config(cx);
                }
            }
        }
    }

    pub fn duplicate_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == project_id) {
            if let Some(idx) = p.commands.iter().position(|c| c.id == command_id) {
                let mut copy = p.commands[idx].clone();
                copy.id = gen_id("c");
                copy.name = format!("{} (副本)", copy.name);
                p.commands.insert(idx + 1, copy);
                self.persist_config(cx);
            }
        }
    }

    pub fn delete_project(&mut self, project_id: &str, cx: &mut Context<Self>) {
        self.stop_project_all(project_id, cx);
        let prefix = format!("{project_id}::");
        self.open_tabs.retain(|t| !t.key.starts_with(&prefix));
        if self
            .selected_key
            .as_ref()
            .is_some_and(|k| k.starts_with(&prefix))
        {
            self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
            self.recompute_filtered();
        }
        xon_core::remove_project_in_config(&mut self.config, project_id);
        self.persist_config(cx);
    }

    pub fn delete_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let key = command_key(project_id, command_id);
        self.stop_command(&key, cx);
        self.open_tabs.retain(|t| t.key != key);
        if self.selected_key.as_deref() == Some(&key) {
            self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
            self.recompute_filtered();
        }
        if let Some(p) = xon_core::find_project_mut(&mut self.config, project_id) {
            p.commands.retain(|c| c.id != command_id);
        }
        for s in &mut self.config.scenarios {
            s.items
                .retain(|it| !(it.project_id == project_id && it.command_id == command_id));
        }
        self.persist_config(cx);
    }

    pub fn move_scenario(&mut self, scenario_id: &str, delta: isize, cx: &mut Context<Self>) {
        if let Some(idx) = self
            .config
            .scenarios
            .iter()
            .position(|s| s.id == scenario_id)
        {
            let next = (idx as isize + delta)
                .clamp(0, (self.config.scenarios.len().saturating_sub(1)) as isize)
                as usize;
            if next != idx {
                let s = self.config.scenarios.remove(idx);
                self.config.scenarios.insert(next, s);
                self.persist_config(cx);
            }
        }
    }

    pub fn duplicate_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        if let Some(idx) = self
            .config
            .scenarios
            .iter()
            .position(|s| s.id == scenario_id)
        {
            let mut copy = self.config.scenarios[idx].clone();
            copy.id = gen_id("s");
            copy.name = format!("{} (副本)", copy.name);
            self.config.scenarios.insert(idx + 1, copy);
            self.persist_config(cx);
        }
    }

    pub fn delete_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        self.stop_scenario(scenario_id, cx);
        self.config.scenarios.retain(|s| s.id != scenario_id);
        self.expanded_scenarios.remove(scenario_id);
        self.persist_config(cx);
    }

    pub fn clear_selected_log(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &self.selected_key {
            self.logs_by_key.remove(key);
            self.filtered_indices.clear();
            if self.aggregate_mode {
                self.recompute_aggregate();
            }
            cx.notify();
        }
    }

    // ---- 弹窗打开与提交 ----
    pub fn open_edit_modal(
        &mut self,
        kind: EditKind,
        mode: EditMode,
        project_id: Option<String>,
        command_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let proj = project_id
            .as_deref()
            .and_then(|pid| self.all_projects_list().into_iter().find(|p| p.id == pid));
        let cmd = match (&proj, &command_id) {
            (Some(p), Some(cid)) => p.commands.iter().find(|c| c.id == *cid).cloned(),
            _ => None,
        };
        let title = match (kind, mode) {
            (EditKind::Project, EditMode::Edit) => "编辑项目".into(),
            (EditKind::Project, EditMode::Create) => "新建项目".into(),
            (EditKind::Command, EditMode::Edit) => "编辑命令".into(),
            (EditKind::Command, EditMode::Create) => proj
                .as_ref()
                .map(|p| format!("新建命令 · {}", p.name))
                .unwrap_or_else(|| "新建命令".into()),
        };

        let (init_name, init_env_map) = match (kind, &proj, &cmd) {
            (EditKind::Project, Some(p), _) if mode == EditMode::Edit => {
                (p.name.clone(), p.env.clone())
            }
            (EditKind::Command, _, Some(c)) if mode == EditMode::Edit => {
                (c.name.clone(), c.env.clone())
            }
            _ => (String::new(), HashMap::new()),
        };
        let env_text = Self::sorted_env_text(&init_env_map);

        let p_edit = if mode == EditMode::Edit {
            proj.as_ref()
        } else {
            None
        };
        let c_edit = if mode == EditMode::Edit {
            cmd.as_ref()
        } else {
            None
        };
        let pipe = c_edit.and_then(|c| c.pipeline.as_ref());

        let cmd_kind = c_edit
            .map(|c| {
                if !c.kind.is_empty() {
                    c.kind.clone()
                } else if is_task_command(c) {
                    "task".into()
                } else {
                    "service".into()
                }
            })
            .unwrap_or_else(|| "service".into());

        let mcp_allowed = match (&project_id, &command_id) {
            (Some(pid), Some(cid)) => {
                self.mcp_status.allow_all
                    || self
                        .mcp_status
                        .authorized
                        .iter()
                        .any(|a| a.project_id == *pid && a.command_id == *cid)
            }
            _ => false,
        };

        self.edit_modal = Some(EditModalState {
            kind,
            mode,
            title,
            project_id,
            command_id,
            name_input: cx
                .new(|cx| InputState::new(window, cx).default_value(init_name).placeholder("名称")),
            dir_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(p_edit.map(|p| p.dir.clone()).unwrap_or_default())
                    .placeholder("D:\\workspace\\app")
            }),
            save_dir_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(p_edit.map(|p| p.save_dir.clone()).unwrap_or_default())
                    .placeholder("本地产物目录或 URL")
            }),
            ssh_host_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(p_edit.map(|p| p.ssh_host.clone()).unwrap_or_default())
                    .placeholder("root@10.0.0.2")
            }),
            git_tunnel_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(p_edit.map(|p| p.git_tunnel.clone()).unwrap_or_default())
                    .placeholder("1080:127.0.0.1:7890")
            }),
            remote_save_dir_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(p_edit.map(|p| p.remote_save_dir.clone()).unwrap_or_default())
                    .placeholder("/data/images")
            }),
            remote_public_url_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(p_edit.map(|p| p.remote_public_url.clone()).unwrap_or_default())
                    .placeholder("http://host/images")
            }),
            load_dot_env: p_edit.is_some_and(|p| p.load_dot_env),
            cmd_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(c_edit.map(|c| c.cmd.clone()).unwrap_or_default())
                    .placeholder("pnpm run dev")
            }),
            stop_cmd_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(c_edit.map(|c| c.stop_cmd.clone()).unwrap_or_default())
                    .placeholder("留空由 JobObject 终止")
            }),
            cwd_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(c_edit.map(|c| c.cwd.clone()).unwrap_or_default())
                    .placeholder("留空继承项目目录")
            }),
            ready_rule_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(c_edit.map(|c| c.ready_rule.clone()).unwrap_or_default())
                    .placeholder("port:8080 或 regex:Started")
            }),
            shell: c_edit.map(|c| c.shell.clone()).unwrap_or_else(|| "cmd".into()),
            cmd_kind,
            notify_on_error: c_edit.is_some_and(|c| c.notify_on_error),
            auto_restart: c_edit.is_some_and(|c| c.auto_restart),
            env_input: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .default_value(env_text)
                    .placeholder("KEY=VALUE")
            }),
            pipe_repo_dir: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.repo_dir.clone()).unwrap_or_default())
                    .placeholder("/data/repo/app")
            }),
            pipe_git_url: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.git_url.clone()).unwrap_or_default())
                    .placeholder("可选 Git 地址")
            }),
            pipe_git_branch: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.git_branch.clone()).unwrap_or_default())
                    .placeholder("main")
            }),
            pipe_image_name: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.image_name.clone()).unwrap_or_default())
                    .placeholder("my-service")
            }),
            pipe_image_tag: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(
                        pipe.map(|x| x.image_tag.clone())
                            .unwrap_or_else(|| "latest".into()),
                    )
                    .placeholder("latest")
            }),
            pipe_dockerfile: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.dockerfile_path.clone()).unwrap_or_default())
                    .placeholder("Dockerfile")
            }),
            pipe_context: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(
                        pipe.map(|x| x.build_context.clone())
                            .unwrap_or_else(|| ".".into()),
                    )
                    .placeholder(".")
            }),
            pipe_ssh_host: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.ssh_host.clone()).unwrap_or_default())
                    .placeholder("留空继承项目")
            }),
            pipe_git_tunnel: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.git_tunnel.clone()).unwrap_or_default())
                    .placeholder("留空继承项目")
            }),
            pipe_remote_save_dir: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(pipe.map(|x| x.remote_save_dir.clone()).unwrap_or_default())
                    .placeholder("远端保存目录")
            }),
            pipe_remote_public_url: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(
                        pipe.map(|x| x.remote_public_url.clone())
                            .unwrap_or_default(),
                    )
                    .placeholder("远端下载 URL")
            }),
            pipe_git_pull: pipe.map(|x| x.git_pull).unwrap_or(true),
            pipe_export_tar: pipe.map(|x| x.export_tar).unwrap_or(true),
            pipe_prune: pipe.map(|x| x.prune_after_build).unwrap_or(true),
            mcp_allowed,
            error_msg: None,
        });
        cx.notify();
    }

    pub fn submit_edit_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.edit_modal.take() else {
            return;
        };
        let name = m.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            let mut m = m;
            m.error_msg = Some("名称必填".into());
            self.edit_modal = Some(m);
            cx.notify();
            return;
        }

        let mut env = HashMap::new();
        for raw in m.env_input.read(cx).value().lines() {
            let line = raw.trim();
            if let Some((k, v)) = line.split_once('=') {
                if !k.trim().is_empty() {
                    env.insert(k.trim().to_owned(), v.trim().to_owned());
                }
            }
        }

        if m.kind == EditKind::Project {
            let dir = m.dir_input.read(cx).value().trim().to_string();
            let save_dir = m.save_dir_input.read(cx).value().trim().to_string();
            let ssh_host = m.ssh_host_input.read(cx).value().trim().to_string();
            let git_tunnel = m.git_tunnel_input.read(cx).value().trim().to_string();
            let remote_save_dir = m.remote_save_dir_input.read(cx).value().trim().to_string();
            let remote_public_url = m
                .remote_public_url_input
                .read(cx)
                .value()
                .trim()
                .to_string();

            if m.mode == EditMode::Edit {
                if let Some(pid) = m.project_id.as_deref() {
                    if let Some(p) = xon_core::find_project_mut(&mut self.config, pid) {
                        p.name = name;
                        p.dir = dir;
                        p.save_dir = save_dir;
                        p.ssh_host = ssh_host;
                        p.git_tunnel = git_tunnel;
                        p.remote_save_dir = remote_save_dir;
                        p.remote_public_url = remote_public_url;
                        p.env = env;
                        p.load_dot_env = m.load_dot_env;
                    }
                }
            } else {
                self.config.projects.push(Project {
                    id: gen_id("p"),
                    name,
                    dir,
                    save_dir,
                    ssh_host,
                    git_tunnel,
                    remote_save_dir,
                    remote_public_url,
                    env,
                    load_dot_env: m.load_dot_env,
                    collapsed: false,
                    commands: Vec::new(),
                });
            }
            self.persist_config(cx);
            cx.notify();
            return;
        }

        let Some(pid) = m.project_id.clone() else {
            return;
        };
        let is_pipe = m.cmd_kind == "pipeline";
        let cmd_spec = if is_pipe {
            let img = m.pipe_image_name.read(cx).value().trim().to_string();
            let df = m.pipe_dockerfile.read(cx).value().trim().to_string();
            let repo = m.pipe_repo_dir.read(cx).value().trim().to_string();
            if img.is_empty() || df.is_empty() || repo.is_empty() {
                let mut m = m;
                m.error_msg = Some("需填写镜像名、Dockerfile 与远端仓库路径".into());
                self.edit_modal = Some(m);
                cx.notify();
                return;
            }
            let pipe = PipelineSpec {
                repo_dir: repo,
                git_url: m.pipe_git_url.read(cx).value().trim().to_string(),
                git_branch: m.pipe_git_branch.read(cx).value().trim().to_string(),
                image_name: img,
                image_tag: {
                    let t = m.pipe_image_tag.read(cx).value().trim().to_string();
                    if t.is_empty() { "latest".into() } else { t }
                },
                dockerfile_path: df,
                build_context: {
                    let c = m.pipe_context.read(cx).value().trim().to_string();
                    if c.is_empty() { ".".into() } else { c }
                },
                git_pull: m.pipe_git_pull,
                export_tar: m.pipe_export_tar,
                ssh_host: m.pipe_ssh_host.read(cx).value().trim().to_string(),
                git_tunnel: m.pipe_git_tunnel.read(cx).value().trim().to_string(),
                remote_save_dir: m.pipe_remote_save_dir.read(cx).value().trim().to_string(),
                remote_public_url: m
                    .pipe_remote_public_url
                    .read(cx)
                    .value()
                    .trim()
                    .to_string(),
                prune_after_build: m.pipe_prune,
            };
            CommandSpec {
                id: m.command_id.clone().unwrap_or_else(|| gen_id("c")),
                name,
                cmd: format_pipeline_summary(&pipe),
                stop_cmd: String::new(),
                shell: "powershell".into(),
                cwd: String::new(),
                env,
                notify_on_error: m.notify_on_error,
                auto_restart: false,
                ready_rule: String::new(),
                kind: "pipeline".into(),
                pipeline: Some(pipe),
            }
        } else {
            let cmd_text = m.cmd_input.read(cx).value().trim().to_string();
            if cmd_text.is_empty() {
                let mut m = m;
                m.error_msg = Some("启动命令必填".into());
                self.edit_modal = Some(m);
                cx.notify();
                return;
            }
            CommandSpec {
                id: m.command_id.clone().unwrap_or_else(|| gen_id("c")),
                name,
                cmd: cmd_text,
                stop_cmd: m.stop_cmd_input.read(cx).value().trim().to_string(),
                shell: m.shell.clone(),
                cwd: m.cwd_input.read(cx).value().trim().to_string(),
                env,
                notify_on_error: m.notify_on_error,
                auto_restart: m.auto_restart,
                ready_rule: m.ready_rule_input.read(cx).value().trim().to_string(),
                kind: m.cmd_kind.clone(),
                pipeline: None,
            }
        };

        let cid = cmd_spec.id.clone();
        if let Some(p) = xon_core::find_project_mut(&mut self.config, &pid) {
            if m.mode == EditMode::Edit {
                if let Some(slot) = p.commands.iter_mut().find(|c| c.id == cid) {
                    *slot = cmd_spec;
                }
            } else {
                p.commands.push(cmd_spec);
            }
        }
        self.persist_config(cx);
        if m.mode == EditMode::Edit {
            let _guard = self.tokio_rt.enter();
            if let Ok(st) = self
                .mcp_ctrl
                .set_command_allowed(pid.clone(), cid.clone(), m.mcp_allowed)
            {
                self.mcp_status = st;
            }
        }
        self.select_command(&pid, &cid, cx);
    }

    pub fn open_scenario_modal(
        &mut self,
        scenario: Option<Scenario>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut checked = HashSet::new();
        let mut delay_inputs = HashMap::new();
        let mut wait_inputs = HashMap::new();
        if let Some(s) = &scenario {
            for it in &s.items {
                let k = command_key(&it.project_id, &it.command_id);
                checked.insert(k.clone());
                let val = it.delay_seconds.to_string();
                delay_inputs.insert(
                    k.clone(),
                    cx.new(|cx| InputState::new(window, cx).default_value(val).placeholder("0")),
                );
                let wf = it.wait_for.clone();
                wait_inputs.insert(
                    k,
                    cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value(wf)
                            .placeholder("port:8080")
                    }),
                );
            }
        }
        let init_name = scenario.as_ref().map(|s| s.name.clone()).unwrap_or_default();
        self.scenario_modal = Some(ScenarioModalState {
            editing_id: scenario.map(|s| s.id),
            name_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(init_name)
                    .placeholder("方案名称")
            }),
            search_input: cx.new(|cx| InputState::new(window, cx).placeholder("搜索命令…")),
            checked,
            delay_inputs,
            wait_inputs,
            error_msg: None,
        });
        cx.notify();
    }

    pub fn submit_scenario_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.scenario_modal.take() else {
            return;
        };
        let name = m.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            let mut m = m;
            m.error_msg = Some("名称必填".into());
            self.scenario_modal = Some(m);
            cx.notify();
            return;
        }
        let mut items = Vec::new();
        for p in self.all_projects_list() {
            for c in &p.commands {
                let k = command_key(&p.id, &c.id);
                if m.checked.contains(&k) {
                    let d = m
                        .delay_inputs
                        .get(&k)
                        .and_then(|inp| inp.read(cx).value().trim().parse::<u32>().ok())
                        .unwrap_or(0);
                    let w = m
                        .wait_inputs
                        .get(&k)
                        .map(|inp| inp.read(cx).value().trim().to_string())
                        .unwrap_or_default();
                    items.push(ScenarioItem {
                        project_id: p.id.clone(),
                        command_id: c.id.clone(),
                        delay_seconds: d,
                        wait_for: w,
                    });
                }
            }
        }
        if let Some(sid) = m.editing_id {
            if let Some(s) = self.config.scenarios.iter_mut().find(|s| s.id == sid) {
                s.name = name;
                s.items = items;
            }
        } else {
            self.config.scenarios.push(Scenario {
                id: gen_id("s"),
                name,
                items,
            });
        }
        self.persist_config(cx);
        cx.notify();
    }

    pub fn submit_settings_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.settings_modal.take() else {
            return;
        };
        let accent = m.accent_input.read(cx).value().trim().to_string();
        let hex = accent.strip_prefix('#').unwrap_or(&accent);
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut m = m;
            m.error_msg = Some("强调色需为 6 位 Hex，例如 #4DA3FF".into());
            self.settings_modal = Some(m);
            cx.notify();
            return;
        }
        let custom_bg = m.custom_log_bg_input.read(cx).value().trim().to_string();
        if !custom_bg.is_empty() {
            let h = custom_bg.strip_prefix('#').unwrap_or(&custom_bg);
            if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                let mut m = m;
                m.error_msg = Some("日志底色需为 6 位 Hex 或留空".into());
                self.settings_modal = Some(m);
                cx.notify();
                return;
            }
        }
        self.config.settings.theme = m.theme_id;
        self.config.settings.accent = format!("#{}", hex.to_ascii_uppercase());
        self.config.settings.custom_log_bg = if custom_bg.is_empty() {
            String::new()
        } else {
            format!(
                "#{}",
                custom_bg
                    .strip_prefix('#')
                    .unwrap_or(&custom_bg)
                    .to_ascii_uppercase()
            )
        };
        self.config.settings.ui_font = m.ui_font_input.read(cx).value().trim().to_string();
        self.config.settings.log_font = m.log_font_input.read(cx).value().trim().to_string();
        self.config.settings.ui_font_size = m.ui_size.clamp(11, 18);
        self.config.settings.log_font_size = m.log_size.clamp(10, 18);
        self.config.settings.log_line_height = m.log_line_height.clamp(125, 200);
        self.config.settings.density = m.density;
        self.config.settings.radius = m.radius;
        self.config.settings.text_rendering = m.text_rendering;
        self.config.settings.close_action = m.close_action;
        self.config.settings.log_persist = m.log_persist;
        self.config.settings.crash_snapshot = m.crash_snapshot;
        self.apply_settings_to_theme(cx);
        self.persist_config(cx);
        cx.notify();
    }

    pub fn preview_settings_live(&mut self, cx: &mut Context<Self>) {
        let Some(m) = &self.settings_modal else {
            return;
        };
        let mut temp = self.config.settings.clone();
        temp.theme = m.theme_id.clone();
        let accent = m.accent_input.read(cx).value().trim().to_string();
        if !accent.is_empty() {
            temp.accent = accent;
        }
        temp.custom_log_bg = m.custom_log_bg_input.read(cx).value().trim().to_string();
        temp.ui_font = m.ui_font_input.read(cx).value().trim().to_string();
        temp.log_font = m.log_font_input.read(cx).value().trim().to_string();
        temp.ui_font_size = m.ui_size;
        temp.log_font_size = m.log_size;
        temp.log_line_height = m.log_line_height;
        temp.density = m.density.clone();
        temp.radius = m.radius.clone();
        temp.text_rendering = m.text_rendering.clone();
        self.palette = crate::theme::apply_xon_theme(&temp, cx);
    }

    pub fn toggle_mcp_enabled(&mut self, cx: &mut Context<Self>) {
        let target = !self.mcp_status.enabled;
        let ctrl = Arc::clone(&self.mcp_ctrl);
        let rx = run_on_tokio(&self.tokio_rt, async move { ctrl.set_enabled(target).await });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |app, cx| match res {
                    Ok(status) => {
                        app.mcp_status = status;
                        cx.notify();
                    }
                    Err(e) => {
                        if let Some(m) = &mut app.settings_modal {
                            m.error_msg = Some(e);
                        } else {
                            app.status_toast = Some(e);
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn open_grants_modal(&mut self, cx: &mut Context<Self>) {
        let mut checked = HashSet::new();
        for a in &self.mcp_status.authorized {
            checked.insert(command_key(&a.project_id, &a.command_id));
        }
        self.grants_modal = Some(GrantsModalState {
            allow_all: self.mcp_status.allow_all,
            checked,
            error_msg: None,
        });
        cx.notify();
    }

    pub fn submit_grants_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.grants_modal.take() else {
            return;
        };
        let mut cmds = Vec::new();
        if !m.allow_all {
            for p in self.all_projects_list() {
                for c in &p.commands {
                    let k = command_key(&p.id, &c.id);
                    if m.checked.contains(&k) {
                        cmds.push(AuthorizedCommand {
                            project_id: p.id.clone(),
                            command_id: c.id.clone(),
                        });
                    }
                }
            }
        }
        let _guard = self.tokio_rt.enter();
        match self.mcp_ctrl.set_grants(m.allow_all, cmds) {
            Ok(status) => self.mcp_status = status,
            Err(e) => {
                let mut m = m;
                m.error_msg = Some(e);
                self.grants_modal = Some(m);
            }
        }
        cx.notify();
    }

    pub fn open_port_modal(
        &mut self,
        default_port: Option<u16>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let init_text = default_port.map(|p| p.to_string()).unwrap_or_default();
        let port_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(init_text)
                .placeholder("端口号，如 8080")
        });
        self.port_modal = Some(PortModalState {
            port_input,
            checked_port: None,
            occupants: Vec::new(),
            error_msg: None,
        });
        if let Some(p) = default_port {
            self.inspect_port_modal(p, cx);
        }
        cx.notify();
    }

    pub fn inspect_port_modal(&mut self, port: u16, cx: &mut Context<Self>) {
        let mgr = Arc::clone(&self.proc_mgr);
        let rx = run_on_tokio(&self.tokio_rt, async move { mgr.inspect_port(port) });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(m) = &mut app.port_modal {
                        match res {
                            Ok(list) => {
                                m.checked_port = Some(port);
                                m.occupants = list;
                                m.error_msg = None;
                            }
                            Err(e) => m.error_msg = Some(e),
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn execute_confirm_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.confirm_modal.take() else {
            return;
        };
        match m.action {
            ConfirmAction::DeleteProject(pid) => self.delete_project(&pid, cx),
            ConfirmAction::DeleteCommand(pid, cid) => self.delete_command(&pid, &cid, cx),
            ConfirmAction::DeleteScenario(sid) => self.delete_scenario(&sid, cx),
            ConfirmAction::KillExternalPort { port, pid } => {
                match self.proc_mgr.kill_port_process(port, pid) {
                    Ok(()) => {
                        self.status_toast = Some(format!("已终止 PID {pid}"));
                        self.inspect_port_modal(port, cx);
                    }
                    Err(e) => {
                        if let Some(pm) = &mut self.port_modal {
                            pm.error_msg = Some(e);
                        } else {
                            self.status_toast = Some(e);
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn palette_items(&self) -> Vec<PaletteActionItem> {
        let q = self
            .palette_modal
            .as_ref()
            .map(|p| p.query.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let mut all = Vec::new();
        for p in self.all_projects_list() {
            for c in &p.commands {
                let key = command_key(&p.id, &c.id);
                let running = self.running_by_key.contains_key(&key);
                all.push(PaletteActionItem {
                    badge: if running { "STOP" } else { "RUN" },
                    title: format!("{} · {}", if running { "停止" } else { "启动" }, c.name),
                    subtitle: format!("{} · {}", p.name, c.cmd),
                    kind: PaletteActionKind::ToggleCommand(p.id.clone(), c.id.clone()),
                });
            }
        }
        for s in &self.config.scenarios {
            all.push(PaletteActionItem {
                badge: "SCEN",
                title: format!("运行方案 · {}", s.name),
                subtitle: format!("{} 项", s.items.len()),
                kind: PaletteActionKind::RunScenario(s.id.clone()),
            });
        }
        for t in THEME_PRESETS {
            all.push(PaletteActionItem {
                badge: "THEME",
                title: format!("主题 · {}", t.name),
                subtitle: if t.is_light { "浅色" } else { "深色" }.into(),
                kind: PaletteActionKind::SwitchTheme(t.id),
            });
        }
        all.push(PaletteActionItem {
            badge: "VIEW",
            title: "切换聚合日志".into(),
            subtitle: "跨服务时间线".into(),
            kind: PaletteActionKind::ToggleAggregate,
        });
        all.push(PaletteActionItem {
            badge: "VIEW",
            title: "切换方案栏".into(),
            subtitle: "展开/收起右侧抽屉".into(),
            kind: PaletteActionKind::ToggleDrawer,
        });
        all.push(PaletteActionItem {
            badge: "PORT",
            title: "端口排查".into(),
            subtitle: "查询与清理端口占用".into(),
            kind: PaletteActionKind::OpenPorts,
        });
        all.push(PaletteActionItem {
            badge: "MCP",
            title: "MCP 授权管理".into(),
            subtitle: "命名管道控制".into(),
            kind: PaletteActionKind::OpenMcp,
        });
        all.push(PaletteActionItem {
            badge: "PREF",
            title: "设置中心".into(),
            subtitle: "主题 / 配色 / 字体".into(),
            kind: PaletteActionKind::OpenSettings,
        });
        if !self.running_by_key.is_empty() {
            all.push(PaletteActionItem {
                badge: "STOP",
                title: "停止全部服务".into(),
                subtitle: format!("{} 运行中", self.running_by_key.len()),
                kind: PaletteActionKind::StopAll,
            });
        }
        if q.is_empty() {
            all
        } else {
            all.into_iter()
                .filter(|it| {
                    it.title.to_ascii_lowercase().contains(&q)
                        || it.subtitle.to_ascii_lowercase().contains(&q)
                        || it.badge.to_ascii_lowercase().contains(&q)
                })
                .collect()
        }
    }

    pub fn execute_palette_action(
        &mut self,
        kind: PaletteActionKind,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.palette_modal = None;
        match kind {
            PaletteActionKind::ToggleCommand(pid, cid) => {
                let key = command_key(&pid, &cid);
                if self.running_by_key.contains_key(&key) {
                    self.stop_command(&key, cx);
                } else {
                    self.start_command(&pid, &cid, cx);
                }
            }
            PaletteActionKind::RunScenario(sid) => self.run_scenario(&sid, cx),
            PaletteActionKind::SwitchTheme(tid) => {
                let meta = crate::theme::preset_meta(tid);
                self.config.settings.theme = tid.into();
                self.config.settings.accent = meta.default_accent.into();
                self.config.settings.custom_log_bg.clear();
                self.apply_settings_to_theme(cx);
                self.persist_config(cx);
            }
            PaletteActionKind::ToggleAggregate => {
                self.aggregate_mode = !self.aggregate_mode;
                if self.aggregate_mode {
                    self.recompute_aggregate();
                }
            }
            PaletteActionKind::ToggleDrawer => {
                self.scenario_drawer_open = !self.scenario_drawer_open;
            }
            PaletteActionKind::OpenPorts => {
                if let Some(w) = window {
                    self.open_port_modal(None, w, cx);
                }
            }
            PaletteActionKind::OpenMcp => self.open_grants_modal(cx),
            PaletteActionKind::OpenSettings => {
                if let Some(w) = window {
                    self.open_settings_modal("appearance", w, cx);
                }
            }
            PaletteActionKind::StopAll => self.stop_all_running(cx),
        }
        cx.notify();
    }

    pub fn execute_palette_selected(&mut self, cx: &mut Context<Self>) {
        let idx = self
            .palette_modal
            .as_ref()
            .map(|p| p.selected_idx)
            .unwrap_or(0);
        let items = self.palette_items();
        if let Some(it) = items.get(idx).cloned() {
            self.execute_palette_action(it.kind, None, cx);
        }
    }
}
