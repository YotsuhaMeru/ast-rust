use super::*;

impl Engine {
    pub(super) fn save_path(&self) -> PathBuf {
        self.assets.save_path().to_path_buf()
    }

    pub(super) fn save(&self) -> Result<()> {
        let data = SaveData {
            script: self.script_name.clone(),
            block: self.position.block,
            background: self.background.clone(),
            background_layers: self.background_layers.clone(),
            foregrounds: self
                .foregrounds
                .iter()
                .map(|layer| (layer.id, layer.file.clone(), layer.face.clone()))
                .collect(),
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
        self.background = data.background;
        self.background_layers = data.background_layers;
        self.foregrounds = data
            .foregrounds
            .into_iter()
            .map(|(id, file, face)| Layer {
                id,
                character: None,
                file,
                face,
                path: ":fg/".to_owned(),
                x: 0.0,
                y: 0.0,
            })
            .collect();
        self.wait = WaitState::None;
        Ok(())
    }
}
