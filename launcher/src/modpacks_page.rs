//! Imported modpacks, on the Mods page's Modpacks tab: import a pack, read its coverage report,
//! port what this computer can and play it as its own profile (`horizon_launcher::modpacks`).
use super::*;
use horizon_launcher::browser::horizon::pack as horizon_pack;
use horizon_launcher::modpacks::{self, Imported};
use horizon_port_pack::report::Status;
use std::path::PathBuf;

/// The report's filter: every row, or one status.
pub(super) const FILTERS: [(Option<Status>, &str); 5] = [
    (None, "All"),
    (Some(Status::Ported), "Ported"),
    (Some(Status::Partial), "Partial"),
    (Some(Status::NotYet), "Not yet"),
    (Some(Status::NotNeeded), "Not needed"),
];

/// Lines of the pipeline's log the page shows while it works.
const LOG_SHOWN: usize = 6;

impl Launcher {
    fn open_pack(&self) -> Option<&Imported> {
        let slug = self.pack_open.as_ref()?;
        self.packs.iter().find(|p| &p.slug == slug)
    }

    /// Runs a pipeline step on a thread; its lines and its end arrive as messages.
    pub(super) fn pack_job(
        &mut self,
        job: impl FnOnce(&dyn Fn(String)) -> Result<Imported, String> + Send + 'static,
    ) {
        if self.pack_busy {
            return;
        }
        self.pack_busy = true;
        self.pack_log.clear();
        self.pack_stage = "Starting conversion".into();
        self.pack_progress = 0.02;
        self.pack_error = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let lines = tx.clone();
            let progress = std::cell::Cell::new(0.02_f32);
            let stage = std::cell::RefCell::new("Reading source profile".to_string());
            let jars_started = std::cell::Cell::new(false);
            let reports = std::cell::Cell::new(0_usize);
            let log = move |line: String| {
                if let Some((done, total)) = line
                    .split_whitespace()
                    .next()
                    .and_then(|token| token.split_once('/'))
                    .and_then(|(done, total)| {
                        Some((done.parse::<usize>().ok()?, total.parse::<usize>().ok()?))
                    })
                    .filter(|(done, total)| *total > 0 && *done <= *total)
                {
                    *stage.borrow_mut() = format!("Preserving Java mod files ({done}/{total})");
                    progress.set(0.32 + 0.36 * (done as f32 / total as f32));
                } else if line.starts_with("Importing ") {
                    *stage.borrow_mut() = "Importing source profile".into();
                    progress.set(progress.get().max(0.06));
                } else if line.starts_with("Copied player data:") {
                    *stage.borrow_mut() = "Copying worlds and player settings".into();
                    progress.set(progress.get().max(0.14));
                } else if line.contains("files,") && line.contains("jars read") {
                    if jars_started.get() {
                        *stage.borrow_mut() = "Inspecting downloaded mod files".into();
                        progress.set(progress.get().max(0.73));
                    } else {
                        *stage.borrow_mut() = "Analysing modpack contents".into();
                        progress.set(progress.get().max(0.22));
                    }
                } else if line.starts_with("jars: ") {
                    jars_started.set(true);
                    *stage.borrow_mut() = "Preparing Rust content".into();
                    progress.set(progress.get().max(0.70));
                } else if line.starts_with("oracle facts:") {
                    *stage.borrow_mut() = "Building Rust content".into();
                    progress.set(progress.get().max(0.80));
                } else if jars_started.get()
                    && (line.contains("recipes upgraded")
                        || line.contains("loot tables upgraded")
                        || line.contains("item definitions added"))
                {
                    *stage.borrow_mut() = "Converting supported mod content".into();
                    progress.set((progress.get() + 0.02).min(0.94));
                } else if line.contains(" files: {") {
                    let report_count = reports.get() + 1;
                    reports.set(report_count);
                    if jars_started.get() || report_count > 1 {
                        *stage.borrow_mut() = "Writing final coverage report".into();
                        progress.set(progress.get().max(0.98));
                    } else {
                        *stage.borrow_mut() = "Preparing conversion report".into();
                        progress.set(progress.get().max(0.30));
                    }
                }
                let _ = lines.send(Msg::PackProgress(stage.borrow().clone(), progress.get()));
                let _ = lines.send(Msg::PackLine(line));
            };
            let result = job(&log);
            let _ = tx.send(Msg::PackDone(result.map(Box::new)));
        });
    }

    /// A finished step: the pack's new state, opened.
    pub(super) fn pack_done(&mut self, result: Result<Box<Imported>, String>) {
        self.pack_busy = false;
        match result {
            Ok(pack) => {
                self.pack_stage = if !pack.mods.is_empty() {
                    format!("Rust profile ready; {} Rust-native mods active", pack.mods.len())
                } else if pack.portable > 0 {
                    format!("Scan complete; {} mod JARs have Rust-portable content", pack.portable)
                } else {
                    "Scan complete; no Rust-compatible mod content found yet".into()
                };
                self.pack_progress = 1.0;
                self.mods.report_list.reset();
                self.pack_open = Some(pack.slug.clone());
                self.packs.retain(|p| p.slug != pack.slug);
                self.packs.push(*pack);
                self.packs.sort_by_key(|p| p.title().to_ascii_lowercase());
                // A port is an instance in the sidebar as soon as its work folder exists.
                self.reload_instances();
            }
            Err(e) => {
                self.pack_stage = "Conversion failed".into();
                self.pack_error = Some(e);
            },
        }
    }

    fn convert_profile(&mut self, path: PathBuf) {
        let resources = self
            .selected()
            .filter(|tag| backend::is_prepared(tag))
            .map(|tag| backend::resources(tag));
        // First scan and classify. Porting is a separate action shown after the report is ready.
        self.pack_job(move |log| modpacks::import(&path, log));
    }

    fn choose_pack(&mut self, folder: bool, cx: &mut Context<Self>) {
        // Use the currently prepared Nexora build's tables when available, so content
        // templates are checked against the exact Rust game this profile will play.
        let resources = self
            .selected()
            .filter(|tag| backend::is_prepared(tag))
            .map(|tag| backend::resources(tag));
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some(tr("Create Rust instance").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await {
                if let Some(path) = paths.pop() {
                    let _ = this.update(cx, |this, cx| {
                        // Scan the selected profile and build its per-mod coverage report first.
                        // The player chooses which supported content to carry into Rust afterwards.
                        this.pack_job(move |log| modpacks::import(&path, log));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Ports the open pack; `from` is a folder of the player's jars, chosen when `ask`.
    fn port_pack(&mut self, ask: bool, cx: &mut Context<Self>) {
        let Some(work) = self.open_pack().map(|p| p.work.clone()) else {
            return;
        };
        let resources = self
            .selected()
            .filter(|tag| backend::is_prepared(tag))
            .map(|tag| backend::resources(tag));
        if !ask {
            self.pack_job(move |log| modpacks::port(&work, resources.as_deref(), None, log));
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("Use these jars").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await {
                if let Some(from) = paths.pop() {
                    let _ = this.update(cx, |this, cx| {
                        this.pack_job(move |log| {
                            modpacks::port(&work, resources.as_deref(), Some(&from), log)
                        });
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn play_pack(&mut self, work: PathBuf) {
        // A converted profile plays on the current Nexora game version, after supported data
        // and assets have been carried over to the native format.
        let pack = self.instances.list.iter().find(|i| i.work == work);
        let Some(tag) = pack
            .and_then(|i| self.version_of(i))
            .or_else(|| self.launcher_version())
            .cloned()
        else {
            return;
        };
        if !self.can_start(&tag) {
            return;
        }
        self.pack_error = None;
        self.starting_pack = Some(work);
        self.start_client(tag);
    }
    /// Launches the original locally installed Java profile. The imported Rust profile is
    /// separate; the chosen Java profile is verified locally and uses an offline identity.
    fn play_java_pack(&mut self, work: PathBuf, version_id: String) {
        if self.client.is_some() || self.starting_client.is_some() {
            return;
        }
        let source = match modpacks::java_fallback_profile(&work, &version_id) {
            Ok(source) => source,
            Err(error) => {
                self.pack_error = Some(error);
                return;
            }
        };
        let Some(instance) = instances::list().into_iter().find(|i| i.work == work) else {
            self.pack_error = Some("The imported Rust profile could not be found in Instances.".into());
            return;
        };
        let id = instance.id.clone();
        let name = self
            .accounts
            .name_arg()
            .map(str::to_owned)
            .or_else(|| self.offline_name.clone())
            .unwrap_or_else(|| "Player".into());
        self.pack_error = None;
        self.client_error = None;
        self.crash = None;
        self.starting_client = Some(id.clone());
        self.client_started =
            Some(std::time::SystemTime::now() - std::time::Duration::from_secs(2));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let cmd = backend::java_game_local(
                &source.minecraft_dir,
                &source.game_dir,
                &source.version_id,
                &name,
                None,
                instances::DEFAULT_MEMORY_MB,
                &[],
                None,
            )
            .map(|mut cmd| {
                let vars = horizon_launcher::launch::instance_vars(
                    &instance.name,
                    &instance.id,
                    &source.game_dir,
                    Some(cmd.get_program()),
                );
                cmd.envs(vars.iter().map(|(key, value)| (*key, value)));
                (horizon_launcher::launch::wrap(cmd, &instance.launch), vars)
            });
            let _ = tx.send(Msg::JavaGame(id, source.game_dir, cmd));
        });
    }

    /// Reads the imported packs, once (the sidebar and the Modpacks tab both show them).
    pub(super) fn load_packs(&mut self) {
        if self.packs_loaded.is_none() {
            self.mods.report_list.reset();
            self.packs = modpacks::list();
            self.registry_packs = horizon_pack::list();
            self.reload_instances();
            if self.pack_open.is_none() {
                self.pack_open = self.packs.first().map(|p| p.slug.clone());
            }
            self.packs_loaded = Some(Instant::now());
        }
    }

    /// The imported packs, above the Modpacks tab's search.
    pub(super) fn imported_packs(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        self.load_packs();
        let busy = self.pack_busy;
        let pick = |id: &'static str, label: &'static str, folder: bool| {
            let b = button(id, label, Kind::Secondary, &t);
            if busy {
                disabled(b)
            } else {
                b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.choose_pack(folder, cx);
                    cx.notify();
                }))
            }
        };
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(pick("create-rust-from-pack", "Scan a modpack file…", false))
            .child(pick("create-rust-from-instance", "Scan an installed instance folder…", true))
            .child(text(theme::CAPTION).w_full().text_color(t.muted).child(tr(
                "Nexora scans installed Modrinth App profiles automatically. Scan an instance to create a separate Nexora profile and show a per-mod Ported, Partial or Not yet report. Review the report, then use Port to carry supported content into the Rust game. Play Rust uses only content successfully carried over; Play original Java starts the untouched Modrinth instance with its full Java mod list. Run the instance once in Modrinth App first so its game, loader, libraries, assets and Java runtime are installed locally. Nexora never signs into Microsoft or downloads Minecraft client files. The original profile is never modified.",
            )));
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(section_title("Scan a modrinth instance", "archive", &t))
            .child(actions);

        let detected = modpacks::modrinth_profiles();
        if !detected.is_empty() {
            let mut rows = div().flex().flex_col().gap(px(6.));
            for (i, (name, path)) in detected.into_iter().enumerate() {
                let source = path.clone();
                let action = button(
                    format!("convert-modrinth-profile-{i}"),
                    "Scan instance",
                    Kind::Secondary,
                    &t,
                );
                let action = if busy {
                    disabled(action)
                } else {
                    action.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.convert_profile(source.clone());
                        cx.notify();
                    }))
                };
                rows = rows.child(index_row(
                    i + 1,
                    name,
                    Some(
                        text(theme::CAPTION)
                            .text_color(t.muted)
                            .child(short(&path))
                            .into_any_element(),
                    ),
                    Some(action.into_any_element()),
                    &t,
                ));
            }
            page = page
                .child(section_title("Installed Modrinth App profiles", "archive", &t))
                .child(rows);
        }
        if busy || !self.pack_log.is_empty() {
            page = page.child(self.pack_log_plate(&t));
        }
        if let Some(e) = &self.pack_error {
            page = page.child(notice(e.clone(), &t));
        }
        if !self.registry_packs.is_empty() {
            page = page.child(self.registry_pack_rows(cx));
        }
        if self.packs.is_empty() && !self.registry_packs.is_empty() {
            return page;
        }
        if self.packs.is_empty() {
            return page.child(text(theme::CAPTION).text_color(t.muted).child(tr(
                "No Rust profile yet. Choose a modpack file or browse to an installed Modrinth / Java profile folder.",
            )));
        }
        if self.packs.len() > 1 {
            let mut list = div().flex().flex_col();
            for (i, p) in self.packs.iter().enumerate() {
                let open = self.pack_open.as_ref() == Some(&p.slug);
                let slug = p.slug.clone();
                let right = if open {
                    caps(tr("Open")).text_color(t.accent).into_any_element()
                } else {
                    button(format!("open-{slug}"), "Open", Kind::Ghost, &t)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.pack_open = Some(slug.clone());
                            this.mods.report_list.reset();
                            cx.notify();
                        }))
                        .into_any_element()
                };
                list = list.child(index_row(
                    i + 1,
                    p.title().to_string(),
                    Some(p.summary().into_any_element()),
                    Some(right),
                    &t,
                ));
            }
            page = page.child(list);
        }
        match self.pack_detail(cx) {
            Some(detail) => page.child(detail),
            None => page,
        }
    }

    /// The modpacks installed from Horizon's registry: each plays its own profile.
    fn registry_pack_rows(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut list = div().flex().flex_col();
        for (i, p) in self.registry_packs.iter().enumerate() {
            let (play, remove) = (p.work.clone(), p.work.clone());
            let id = p.id.clone();
            let key = format!("horizon:{id}");
            let confirming = self.confirm_remove.as_deref() == Some(key.as_str());
            let right = div()
                .flex()
                .gap(px(8.))
                .child(
                    button(format!("play-pack-{id}"), "Play", Kind::Primary, &t).on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.play_pack(play.clone());
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    button(
                        format!("remove-pack-{id}"),
                        if confirming {
                            "Remove for good"
                        } else {
                            "Remove"
                        },
                        if confirming {
                            Kind::Secondary
                        } else {
                            Kind::Ghost
                        },
                        &t,
                    )
                    .when(confirming, |b| b.text_color(t.danger))
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            if this.confirm_remove.as_ref() == Some(&key) {
                                match horizon_pack::remove(&remove) {
                                    Ok(()) => this.packs_loaded = None,
                                    Err(e) => this.pack_error = Some(e),
                                }
                                this.confirm_remove = None;
                            } else {
                                this.confirm_remove = Some(key.clone());
                            }
                            cx.notify();
                        },
                    )),
                );
            let detail = trf(
                "{version} from Horizon's registry, its own profile: {mods}",
                &[("version", &p.version), ("mods", &p.mods.join(", "))],
            );
            list = list.child(index_row(
                i + 1,
                p.name.clone(),
                Some(
                    text(theme::CAPTION)
                        .text_color(t.muted)
                        .child(detail)
                        .into_any_element(),
                ),
                Some(right.into_any_element()),
                &t,
            ));
        }
        list
    }

    fn pack_log_plate(&self, t: &Theme) -> Div {
        let start = self.pack_log.len().saturating_sub(LOG_SHOWN);
        plate(t)
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        caps(tr(if self.pack_busy {
                            "Converting"
                        } else if self.pack_error.is_some() {
                            "Failed"
                        } else {
                            "Done"
                        }))
                        .text_color(if self.pack_busy { t.accent } else { t.muted }),
                    )
                    .child(
                        caps(format!("{:.0}%", self.pack_progress * 100.))
                            .text_color(t.muted),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .child(progress_bar(
                        Some((0.02, self.pack_progress.max(0.02))),
                        t,
                    )),
            )
            .child(
                text(theme::CAPTION)
                    .text_color(t.muted)
                    .child(self.pack_stage.clone()),
            )
            .children(self.pack_log.iter().skip(start).map(|line| {
                text(theme::CAPTION)
                    .font_family(theme::MONO)
                    .text_color(t.ink_soft)
                    .truncate()
                    .child(line.clone())
            }))
    }

    fn pack_detail(&self, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.theme;
        let p = self.open_pack()?;
        let mut counts = div().flex().gap(px(12.));
        for (status, label) in FILTERS.iter().skip(1) {
            let status = status.expect("the first filter is All");
            let color = match status {
                Status::Ported => t.success,
                Status::Partial => t.accent,
                _ => t.ink,
            };
            counts = counts.child(
                plate(&t)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(4.))
                    .p(px(16.))
                    .child(
                        text(theme::DISPLAY)
                            .text_color(color)
                            .child(p.count(status).to_string()),
                    )
                    .child(caps(tr(label)).text_color(t.muted)),
            );
        }
        // Prepared, nothing preparing or running (`play_pack` checks the same).
        let can_play = self.can_start_selected();
        let mut buttons = div().flex().flex_wrap().items_center().gap(px(8.));
        let play_label = if p.java_mod_files > 0 {
            if p.mods.is_empty() {
                tr("Play Rust (Java mods inactive)").to_string()
            } else {
                format!(
                    "Play Rust with {} native mods (Java mods inactive)",
                    p.mods.len()
                )
            }
        } else if p.mods.is_empty() {
            tr("Play Rust").to_string()
        } else {
            trf(
                "Play with {count} Rust mods",
                &[("count", &p.mods.len().to_string())],
            )
        };
        let mut play = button("pack-play", play_label, Kind::Primary, &t);
        if !p.can_play() || !can_play || self.pack_busy {
            play = disabled(play);
        } else {
            let work = p.work.clone();
            play = play.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.play_pack(work.clone());
                cx.notify();
            }));
        }
        let java_profiles = if p.pack.format == "instance" {
            modpacks::java_fallback_options(&p.work).unwrap_or_default()
        } else {
            p.pack.installed.clone().into_iter().collect()
        };
        let java_available = !java_profiles.is_empty();
        let mut java_buttons = div().flex().flex_wrap().items_center().gap(px(6.));
        for (index, profile) in java_profiles.iter().enumerate() {
            let version_id = profile.version_id.clone();
            let label = if p.java_mod_files > 0 {
                format!("Play Java · {}", profile.version_id)
            } else {
                format!("Play original Java · {}", profile.version_id)
            };
            let mut java_button = button(
                format!("pack-play-java-{index}"),
                label,
                Kind::Secondary,
                &t,
            );
            if self.pack_busy || self.client.is_some() || self.starting_client.is_some() {
                java_button = disabled(java_button);
            } else {
                let work = p.work.clone();
                java_button = java_button.on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.play_java_pack(work.clone(), version_id.clone());
                        cx.notify();
                    },
                ));
            }
            java_buttons = java_buttons.child(java_button);
        }
        let mut actions = Vec::new();
        if p.portable > 0 {
            actions.push(format!("port {} Rust mods", p.portable));
        }
        if p.indexed_resources > 0 {
            actions.push(format!("get {} resource packs", p.indexed_resources));
        }
        let port_label = if actions.is_empty() {
            tr("No Rust-compatible content to port").to_string()
        } else {
            actions.join(" + ")
        };
        let mut port = button("pack-port", port_label, Kind::Secondary, &t);
        let mut from = button("pack-from", "Use jars from my instance…", Kind::Ghost, &t);
        if self.pack_busy || !p.can_port() {
            port = disabled(port);
            from = disabled(from);
        } else {
            port = port.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.port_pack(false, cx);
                cx.notify();
            }));
            if p.portable == 0 {
                from = disabled(from);
            } else {
                from = from.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.port_pack(true, cx);
                    cx.notify();
                }));
            }
        }
        let confirming = self.confirm_remove.as_deref() == Some(p.slug.as_str());
        let slug = p.slug.clone();
        let work = p.work.clone();
        let remove = button(
            "pack-remove",
            if confirming {
                "Remove for good"
            } else {
                "Remove"
            },
            if confirming {
                Kind::Secondary
            } else {
                Kind::Ghost
            },
            &t,
        )
        .when(confirming, |b| b.text_color(t.danger))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if this.confirm_remove.as_ref() == Some(&slug) {
                match modpacks::remove(&work) {
                    Ok(()) => {
                        this.packs.retain(|p| p.slug != slug);
                        this.pack_open = this.packs.first().map(|p| p.slug.clone());
                        this.mods.report_list.reset();
                    }
                    Err(e) => this.pack_error = Some(e),
                }
                this.confirm_remove = None;
            } else {
                this.confirm_remove = Some(slug.clone());
            }
            cx.notify();
        }));
        buttons = buttons.child(play);
        if p.pack.format == "instance" || p.pack.installed.is_some() {
            // If shared Modrinth metadata has several loader profiles, offer an explicit choice.
            if java_available {
                buttons = buttons.child(java_buttons);
            } else {
                buttons = buttons.child(disabled(button(
                    "pack-java-unavailable",
                    "Java fallback unavailable",
                    Kind::Ghost,
                    &t,
                )));
            }
        }
        buttons = buttons.child(port).child(from).child(remove);
        let mut notes = vec![trf(
            "Nexora inspects every installed mod and ports only features the Rust engine supports. \
             The Rust button starts the converted profile. The Java button starts the untouched \
             original Modrinth instance with its full original Java mod list. These are two separate \
             launch paths: Java mods are not loaded inside the Rust engine. All files stay on this \
             computer; Nexora does not sign in to Microsoft or download Minecraft game files. \
             Converted files and reports live in {folder}.",
            &[("folder", &short(&p.work))],
        )];
        notes.push(format!(
            "{} original Java mod JARs are retained with this profile. They are preserved, not loaded by the Rust game.",
            p.retained_java_mods
        ));
        if p.java_mod_files > 0 {
            notes.push(format!(
                "This profile lists {} Java mod JARs. Play Rust starts only converted native content; Play original Java starts the original Modrinth profile with these Java mods.",
                p.java_mod_files
            ));
        }
        if p.pack.installed.is_some() && !java_available {
            notes.push(tr(
                "The original Java files are not fully installed yet. Open this exact instance once in Modrinth App, let it finish installing its Minecraft version, loader, libraries, assets and Java runtime, then retry. Nexora will not download these files.",
            ).into());
        }
        if p.pack.format == "instance" && p.pack.installed.is_none() {
            if java_available {
                notes.push(tr(
                    "The Modrinth App database does not expose a selected profile JSON here, so Nexora lists matching local Java profiles above. Choose the exact profile shown in Modrinth App.",
                ).into());
            } else {
                notes.push(tr(
                    "Nexora cannot yet identify a local Java version profile for this instance. Run the exact instance once in Modrinth App so it installs its version, loader and libraries. Conversion can still continue, and Nexora will not guess a profile.",
                ).into());
            }
        } else if p.pack.format != "instance" && p.pack.installed.is_none() && p.java_mod_files > 0 {
            notes.push(tr(
                "This import came from an archive and has no original installed Java folder to launch. Choose the installed Modrinth instance folder to enable the Java fallback.",
            ).into());
        }
        if p.retained_java_mods < p.java_mod_files {
            notes.push(format!(
                "{} of {} listed client Java mod JARs are not available locally yet. Use jars from your installed instance or check the download results.",
                p.java_mod_files - p.retained_java_mods,
                p.java_mod_files
            ));
        }
        notes.push(format!(
            "{} resource packs available. Enable them in the game's Resource Packs screen.",
            p.resourcepacks
        ));
        if let Some(jars) = p.jars() {
            notes.push(jars);
        }
        for line in &p.left_off {
            notes.push(trf("Left off: {line}.", &[("line", line)]));
        }
        if !can_play {
            notes.push(tr("Playing needs a prepared Nexora version (Play page).").into());
        }
        let mut rows: Vec<&horizon_port_pack::report::Row> = p
            .rows
            .iter()
            .filter(|r| self.pack_filter.is_none_or(|s| r.status == s))
            .collect();
        rows.sort_by(|a, b| (a.status, &a.key).cmp(&(b.status, &b.key)));
        let filter = segments("pack-filter", &FILTERS, self.pack_filter, &t, {
            let this = cx.entity().downgrade();
            move |value, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.pack_filter = value;
                    this.mods.report_list.reset();
                    cx.notify();
                });
            }
        });
        let row = |i: usize| {
            let r = rows[i];
            let (color, status_label) = match r.status {
                Status::Ported => (t.success, tr("Ported")),
                Status::Partial => (t.accent, tr("Partial")),
                Status::NotYet => (t.ink_soft, tr("Not yet")),
                Status::NotNeeded => (t.muted, tr("Not needed")),
            };
            let name = if r.name.is_empty() || r.name == r.key {
                r.key.clone()
            } else {
                format!("{}  ({})", r.name, r.key)
            };
            let detail = format!("{} · {} · {}: {}", r.class, r.tier, r.license, r.reason);
            index_row(
                i + 1,
                name,
                Some(detail.into_any_element()),
                Some(
                    caps(status_label)
                        .flex_none()
                        .text_color(color)
                        .into_any_element(),
                ),
                &t,
            )
        };
        let list = self.mods.report_list.column(
            &self.content_scroll.handle,
            rows.len(),
            8.,
            |_| false,
            row,
        );
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            text(theme::TITLE)
                                .text_color(t.ink)
                                .child(p.title().to_string()),
                        )
                        .child(text(theme::UI).text_color(t.muted).child(p.summary())),
                )
                .child(counts)
                .child(buttons)
                .children(self.client_error.clone().map(|e| notice(e, &t)))
                .children(notes.into_iter().map(|n| {
                    text(theme::CAPTION)
                        .max_w(px(720.))
                        .text_color(t.muted)
                        .child(n)
                }))
                .child(div().flex().child(filter))
                .child(list),
        )
    }
}
