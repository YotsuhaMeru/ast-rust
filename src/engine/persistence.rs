use super::*;

impl Engine {
    pub(super) fn save_path(&self) -> PathBuf {
        self.assets.save_path().to_path_buf()
    }

    pub(super) fn save(&self) -> Result<()> {
        let data = SaveData {
            script: self.script_name.clone(),
            block: self.position.block,
            command: self.position.command,
            background: self.background.clone(),
            base_background_layer: self.base_background_layer.clone(),
            background_layers: self.background_layers.clone(),
            foregrounds: self
                .foregrounds
                .iter()
                .map(|layer| (layer.id, layer.file.clone(), layer.face.clone()))
                .collect(),
            framed_foregrounds: self.framed_foregrounds.clone(),
            flags: self.flags.clone(),
            save_title: self.save_title.clone(),
            unlocked_scenes: self.unlocked_scenes.clone(),
        };
        fs::write(self.save_path(), serde_json::to_vec_pretty(&data)?)?;
        Ok(())
    }

    pub(super) async fn load_save(&mut self) -> Result<()> {
        let bytes = fs::read(self.save_path()).context("no Rust quick-save exists")?;
        self.stop_all_audio();
        let data: SaveData = serde_json::from_slice(&bytes)?;
        self.switch_script(&data.script, None).await?;
        self.position.block = data.block.min(self.script.blocks.len().saturating_sub(1));
        self.position.command = data.command.min(
            self.script
                .blocks
                .get(self.position.block)
                .map_or(0, |block| block.commands.len()),
        );
        self.background = data.background;
        self.base_background_layer = data.base_background_layer;
        self.background_layers = data.background_layers;
        self.foregrounds = data
            .foregrounds
            .into_iter()
            .map(|(id, file, face)| Layer {
                id,
                character: None,
                position_group: String::new(),
                file,
                face,
                path: ":fg/".to_owned(),
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
                tween: ImageTween::default(),
            })
            .collect();
        self.framed_foregrounds = data
            .framed_foregrounds
            .into_iter()
            .map(|mut frame| {
                frame.started = f64::NEG_INFINITY;
                frame.entry_x = 0.0;
                frame
            })
            .collect();
        self.flags = data.flags;
        self.save_title = data.save_title;
        self.unlocked_scenes = data.unlocked_scenes;
        self.pending_scene_snapshot = None;
        self.transition = None;
        self.wait = WaitState::None;
        Ok(())
    }
}
