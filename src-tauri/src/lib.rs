mod audio;
mod image;
mod media;
mod paths;
mod plan;
mod run;
mod settings;
mod stems;
mod tags;
mod tools;
mod video;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(run::Jobs::default())
        .invoke_handler(tauri::generate_handler![
            tools::tools_status,
            media::probe_media,
            media::thumbnail,
            image::convert_image,
            video::plan_whatsapp,
            video::convert_video,
            audio::convert_audio,
            stems::stems_status,
            stems::stems_install,
            stems::separate_stems,
            tags::read_tags,
            tags::write_tags,
            settings::get_output_settings,
            settings::set_output,
            run::cancel_job,
        ])
        .run(tauri::generate_context!())
        .expect("error while running recast");
}
