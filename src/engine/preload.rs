use super::*;

impl Engine {
    pub(super) fn schedule_current_script_preload(&mut self) {
        self.preload_generation = self.preload_generation.wrapping_add(1);
        let preload = script_preload_assets(&self.assets, &self.script);
        let mut retained_images = preload.images.iter().cloned().collect::<HashSet<_>>();
        self.collect_visible_image_keys(&mut retained_images);
        let mut retained_sounds = preload.sounds.iter().cloned().collect::<HashSet<_>>();
        self.collect_playing_sound_keys(&mut retained_sounds);

        self.textures.retain(|key, _| retained_images.contains(key));
        self.image_positions
            .retain(|key, _| retained_images.contains(key));
        self.sounds.retain(|key, _| retained_sounds.contains(key));

        self.preload_queue.clear();
        self.preload_queue.extend(
            preload
                .images
                .into_iter()
                .filter(|key| !self.textures.contains_key(key))
                .map(PreloadItem::Image),
        );
        self.preload_queue.extend(
            preload
                .sounds
                .into_iter()
                .filter(|key| !self.sounds.contains_key(key))
                .map(PreloadItem::Sound),
        );
        self.preload_total = self.preload_queue.len();
    }

    pub(super) fn collect_visible_image_keys(&self, keys: &mut HashSet<String>) {
        if let Some(background) = &self.background {
            keys.insert(background.clone());
        }
        if let Some(layer) = &self.base_background_layer {
            self.collect_background_layer_image_keys(layer, keys);
        }
        for layer in &self.background_layers {
            self.collect_background_layer_image_keys(layer, keys);
        }
        for layer in &self.foregrounds {
            self.collect_layer_image_keys(layer, keys);
        }
        for frame in &self.framed_foregrounds {
            self.collect_framed_foreground_image_keys(frame, keys);
        }
        if let Some(portrait) = &self.active_portrait {
            self.collect_portrait_image_keys(portrait, keys);
        }
        if let Some(transition) = &self.transition {
            if let TransitionKind::Rule { texture } = &transition.kind {
                keys.insert(texture.clone());
            }
            if let Some(background) = &transition.source.background {
                keys.insert(background.clone());
            }
            if let Some(layer) = &transition.source.base_background_layer {
                self.collect_background_layer_image_keys(layer, keys);
            }
            for layer in &transition.source.background_layers {
                self.collect_background_layer_image_keys(layer, keys);
            }
            for layer in &transition.source.foregrounds {
                self.collect_layer_image_keys(layer, keys);
            }
            for frame in &transition.source.framed_foregrounds {
                self.collect_framed_foreground_image_keys(frame, keys);
            }
        }
    }

    pub(super) fn collect_background_layer_image_keys(
        &self,
        layer: &ImageLayer,
        keys: &mut HashSet<String>,
    ) {
        if !layer.composite_pieces.is_empty() {
            for piece in &layer.composite_pieces {
                if let Some(key) = self.resolve_image(&piece.file, &layer.path) {
                    keys.insert(key);
                }
            }
        } else if layer.animation_frames.is_empty() {
            if let Some(key) = self.resolve_image(&layer.file, &layer.path) {
                keys.insert(key);
            }
        } else {
            for frame in &layer.animation_frames {
                if let Some(key) = self.resolve_image(frame, &layer.path) {
                    keys.insert(key);
                }
            }
        }
    }

    pub(super) fn collect_layer_image_keys(&self, layer: &Layer, keys: &mut HashSet<String>) {
        if let Some(key) = self.resolve_image(&layer.file, &layer.path) {
            keys.insert(key);
        }
        if let Some(face) = &layer.face
            && let Some(key) = self.resolve_image(face, &layer.path)
        {
            keys.insert(key);
        }
    }

    pub(super) fn collect_framed_foreground_image_keys(
        &self,
        frame: &FramedForeground,
        keys: &mut HashSet<String>,
    ) {
        if let Some(key) = self.resolve_image(&frame.background_file, &frame.background_path) {
            keys.insert(key);
        }
        if let Some(key) = self.resolve_image(&frame.frame, ":mask/") {
            keys.insert(key);
        }
        if let Some(key) = self.resolve_image(&frame.frame, ":fgf/") {
            keys.insert(key);
        }
        if let Some(layer) = &frame.foreground {
            self.collect_layer_image_keys(layer, keys);
        }
    }

    pub(super) fn collect_portrait_image_keys(
        &self,
        portrait: &MessagePortrait,
        keys: &mut HashSet<String>,
    ) {
        if let Some(key) = self.resolve_image(&portrait.file, &portrait.path) {
            keys.insert(key);
        }
        if let Some(face) = &portrait.face
            && let Some(key) = self.resolve_image(face, &portrait.path)
        {
            keys.insert(key);
        }
    }

    pub(super) fn collect_playing_sound_keys(&self, keys: &mut HashSet<String>) {
        if let Some(bgm) = &self.bgm {
            keys.insert(bgm.active_key.clone());
            if let Some(continuation) = &bgm.continuation {
                keys.insert(continuation.clone());
            }
        }
        if let Some(voice) = &self.voice {
            keys.insert(voice.active_key.clone());
        }
        keys.extend(
            self.loop_voices
                .values()
                .map(|playback| playback.active_key.clone()),
        );
        keys.extend(
            self.effects
                .values()
                .map(|playback| playback.active_key.clone()),
        );
    }

    pub(super) async fn preload_next_asset(&mut self) {
        while let Ok(result) = self.preload_receiver.try_recv() {
            self.preload_active = self.preload_active.saturating_sub(1);
            if result.generation != self.preload_generation {
                continue;
            }
            let asset = match result.asset {
                Ok(asset) => asset,
                Err(error) => {
                    eprintln!("[load error] asset preload: {error:#}");
                    continue;
                }
            };
            match asset {
                PreparedAsset::Image {
                    key,
                    width,
                    height,
                    rgba,
                    position,
                } => self.insert_prepared_texture(key, width, height, &rgba, position),
                PreparedAsset::Sound { key, bytes } => {
                    self.insert_prepared_sound(key, &bytes).await
                }
            }
            // GPU uploads and audio registration remain on the main thread. Limit
            // them to one per frame so completed workers cannot cause a frame spike.
            break;
        }

        while self.preload_active < self.preload_workers {
            let Some(item) = self.preload_queue.pop_front() else {
                break;
            };
            let key = match &item {
                PreloadItem::Image(key) | PreloadItem::Sound(key) => key,
            };
            let job = match self.assets.read_job(key) {
                Ok(job) => job,
                Err(_) => continue,
            };
            let sender = self.preload_sender.clone();
            let generation = self.preload_generation;
            self.preload_active += 1;
            thread::spawn(move || {
                let asset = job
                    .read()
                    .and_then(|bytes| prepare_preload_asset(item, bytes));
                let _ = sender.send(PreloadResult { generation, asset });
            });
        }
    }

    pub(super) fn resolve_image(&self, file: &str, tag_path: &str) -> Option<String> {
        image_candidates(self.assets.config(), file, tag_path)
            .into_iter()
            .find(|candidate| self.assets.contains(candidate))
    }

    pub(super) fn resolve_image_animation(
        &self,
        file: &str,
        tag_path: &str,
    ) -> Option<ImageAnimation> {
        let descriptor = image_animation_descriptor(self.assets.config(), file, tag_path);
        if !self.assets.contains(&descriptor) {
            return None;
        }
        let source = self.assets.read_string(&descriptor).ok()?;
        parse_image_animation(&source)
    }

    pub(super) fn resolve_image_composite(
        &self,
        file: &str,
        tag_path: &str,
    ) -> Option<ImageComposite> {
        let descriptor = image_animation_descriptor(self.assets.config(), file, tag_path);
        if !self.assets.contains(&descriptor) {
            return None;
        }
        let source = self.assets.read_string(&descriptor).ok()?;
        parse_image_composite(&source)
    }

    pub(super) fn preload_texture(&mut self, key: &str) {
        if self.textures.contains_key(key) {
            return;
        }
        let bytes = match self.assets.read(key) {
            Ok(bytes) => bytes,
            Err(_) => return,
        };
        self.insert_texture(key.to_owned(), &bytes);
    }

    pub(super) fn insert_texture(&mut self, key: String, bytes: &[u8]) {
        if self.textures.contains_key(&key) {
            return;
        }
        self.image_positions
            .entry(key.clone())
            .or_insert_with(|| png_position(bytes));
        let texture = Texture2D::from_file_with_format(bytes, None);
        texture.set_filter(FilterMode::Linear);
        self.textures.insert(key, texture);
    }

    pub(super) fn insert_prepared_texture(
        &mut self,
        key: String,
        width: u16,
        height: u16,
        rgba: &[u8],
        position: Option<(f32, f32)>,
    ) {
        if self.textures.contains_key(&key) {
            return;
        }
        self.image_positions
            .insert(key.clone(), position.map(|(x, y)| vec2(x, y)));
        let texture = Texture2D::from_rgba8(width, height, rgba);
        texture.set_filter(FilterMode::Linear);
        self.textures.insert(key, texture);
    }

    pub(super) async fn texture(&mut self, key: &str) -> Option<Texture2D> {
        self.preload_texture(key);
        self.textures.get(key).cloned()
    }

    pub(super) fn image_position(&mut self, key: &str) -> Vec2 {
        if !self.image_positions.contains_key(key) {
            let position = match self.assets.read(key) {
                Ok(bytes) => png_position(&bytes),
                Err(_) => None,
            };
            self.image_positions.insert(key.to_owned(), position);
        }
        self.image_positions
            .get(key)
            .copied()
            .flatten()
            .unwrap_or(Vec2::ZERO)
    }

    pub(super) fn foreground_image_position(
        &mut self,
        group: &str,
        body: &str,
        file: &str,
        key: &str,
    ) -> Vec2 {
        let position = (!group.is_empty())
            .then(|| self.assets.config().foreground_position(group, file))
            .flatten()
            .or_else(|| self.assets.config().foreground_position_for(body, file));
        position
            .map(|(x, y)| vec2(x, y))
            .unwrap_or_else(|| self.image_position(key))
    }
}

pub(super) fn prepare_preload_asset(item: PreloadItem, bytes: Vec<u8>) -> Result<PreparedAsset> {
    match item {
        PreloadItem::Image(key) => {
            let position = png_position(&bytes).map(|position| (position.x, position.y));
            let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                .context("failed to decode preloaded PNG")?
                .into_rgba8();
            let width = u16::try_from(image.width()).context("preloaded image is too wide")?;
            let height = u16::try_from(image.height()).context("preloaded image is too tall")?;
            Ok(PreparedAsset::Image {
                key,
                width,
                height,
                rgba: image.into_raw(),
                position,
            })
        }
        PreloadItem::Sound(key) => Ok(PreparedAsset::Sound {
            key,
            bytes: prepare_sound_for_quad_snd(&bytes).unwrap_or(bytes),
        }),
    }
}

#[derive(Debug, Default)]
pub(super) struct ScriptPreloadAssets {
    pub(super) images: Vec<String>,
    pub(super) sounds: Vec<String>,
}

fn add_preload_image(images: &mut HashSet<String>, assets: &AssetSource, file: &str, path: &str) {
    for candidate in image_candidates(assets.config(), file, path) {
        if assets.contains(&candidate) {
            images.insert(candidate);
            return;
        }
    }
    let descriptor = image_animation_descriptor(assets.config(), file, path);
    if !assets.contains(&descriptor) {
        return;
    }
    let Ok(source) = assets.read_string(&descriptor) else {
        return;
    };
    let files = if let Some(animation) = parse_image_animation(&source) {
        animation.frames
    } else if let Some(composite) = parse_image_composite(&source) {
        composite
            .pieces
            .into_iter()
            .map(|piece| piece.file)
            .collect()
    } else {
        return;
    };
    for file in files {
        if let Some(candidate) = image_candidates(assets.config(), &file, path)
            .into_iter()
            .find(|candidate| assets.contains(candidate))
        {
            images.insert(candidate);
        }
    }
}

pub(super) fn script_preload_assets(assets: &AssetSource, script: &Script) -> ScriptPreloadAssets {
    let mut images = HashSet::new();
    let mut sounds = HashSet::new();

    for block in &script.blocks {
        for command in &block.commands {
            match command.name.as_str() {
                "bg" => {
                    if let Some(file) = command.string("file") {
                        add_preload_image(
                            &mut images,
                            assets,
                            file,
                            command.string("path").unwrap_or(":bg/"),
                        );
                    }
                }
                "fg" => {
                    if let Some(file) = command.string("file") {
                        let path = command.string("path").unwrap_or(":fg/");
                        let mode = command.integer("mode");
                        // Mode 1 only updates the message-window portrait. Looking
                        // for its body and face in the stage directory is not only
                        // unnecessary: Hamidashi's `suk` portrait exists solely in
                        // `fg/suk/fa`, so native stage-path probes are guaranteed to
                        // miss and must not be treated as descriptor loads.
                        if mode != Some(1) {
                            add_preload_image(&mut images, assets, file, path);
                            if let Some(face) = command.string("face") {
                                add_preload_image(&mut images, assets, face, path);
                            }
                        }
                        if matches!(mode, Some(1 | 3)) {
                            let portrait_path = message_portrait_path(path);
                            add_preload_image(
                                &mut images,
                                assets,
                                &message_portrait_file(file),
                                &portrait_path,
                            );
                            if let Some(face) = command.string("face") {
                                add_preload_image(&mut images, assets, face, &portrait_path);
                            }
                        }
                    }
                }
                "fgf" if command.integer("mode") != Some(-1) => {
                    let frame = command.string("frame").unwrap_or("frame_rt");
                    add_preload_image(&mut images, assets, frame, ":mask/");
                    add_preload_image(&mut images, assets, frame, ":fgf/");
                    let file = command.string("bg").unwrap_or("frame_bg");
                    let path = command.string("bgpx").unwrap_or_else(|| {
                        if command.string("bg").is_some() {
                            ":bg/"
                        } else {
                            ":fgf/"
                        }
                    });
                    add_preload_image(&mut images, assets, file, path);
                }
                "trans" | "extrans" => {
                    if let Some(rule) = runtime::transition_rule_name(command) {
                        add_preload_image(&mut images, assets, &rule, ":rule/");
                    }
                }
                "brandlogo" => {
                    if let Some(mode) = command.string("mode") {
                        add_preload_image(&mut images, assets, mode, ":bg/");
                    } else if command.integer("movie").unwrap_or(0) == 0
                        && let Some(file) = command.string("file")
                    {
                        let key = assets.config().ui_asset("ja", file);
                        if assets.contains(&key) {
                            images.insert(key);
                        }
                    }
                    // System voices are intentionally loaded when played. Voice
                    // clips are generally one-shot and preloading them can retain
                    // a large portion of a game's voice archive in memory.
                }
                "bgm" | "mbgm" | "chmbgm" => {
                    let file = match command.name.as_str() {
                        "mbgm" => command.string("default").or_else(|| {
                            command
                                .string("file")
                                .and_then(|files| files.split(',').next())
                        }),
                        _ => command.string("file"),
                    };
                    if command.integer("stop") != Some(1)
                        && let Some(file) = file
                    {
                        let file = assets.config().bgm_file(file);
                        for candidate in [
                            assets.config().sound_asset("bgm", file),
                            assets.config().sound_asset("bgm", &format!("{file}_a")),
                            assets.config().sound_asset("bgm", &format!("{file}_b")),
                        ] {
                            if assets.contains(&candidate) {
                                sounds.insert(candidate);
                            }
                        }
                    }
                }
                "se" => {
                    if command.integer("stop") != Some(1)
                        && let Some(file) = command.string("file")
                    {
                        for candidate in [
                            assets.config().sound_asset("se", file),
                            assets.config().sound_asset("bgv", file),
                        ] {
                            if assets.contains(&candidate) {
                                sounds.insert(candidate);
                                break;
                            }
                        }
                    }
                }
                // Voice, system-voice, and loop-voice data is deliberately not
                // part of script preloading. It is read on demand by playback.
                "lvo" | "vo2" => {}
                _ => {}
            }
        }
    }

    for dialogue in script.dialogue.values() {
        for command in dialogue
            .delayed_commands
            .iter()
            .flat_map(|event| &event.commands)
            .filter(|command| command.name == "fg")
        {
            let Some(file) = command.string("file") else {
                continue;
            };
            let path = command.string("path").unwrap_or(":fg/");
            if command.integer("mode") == Some(3) {
                add_preload_image(&mut images, assets, file, path);
                if let Some(face) = command.string("face") {
                    add_preload_image(&mut images, assets, face, path);
                }
            }
            if matches!(command.integer("mode"), Some(1 | 3)) {
                let portrait_path = message_portrait_path(path);
                add_preload_image(
                    &mut images,
                    assets,
                    &message_portrait_file(file),
                    &portrait_path,
                );
                if let Some(face) = command.string("face") {
                    add_preload_image(&mut images, assets, face, &portrait_path);
                }
            }
        }
    }

    let mut images = images.into_iter().collect::<Vec<_>>();
    let mut sounds = sounds.into_iter().collect::<Vec<_>>();
    images.sort();
    sounds.sort();
    ScriptPreloadAssets { images, sounds }
}
