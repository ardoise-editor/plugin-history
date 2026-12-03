//! The texts of the plugin, in English and French.

pub fn t(french: bool, key: &str) -> &'static str {
    let (en, fr) = match key {
        "title" => ("Local history", "Historique local"),
        "pick" => (
            "Open a file, then Local History: Show (or the menu of a file or folder)",
            "Ouvrez un fichier, puis Historique local : afficher (ou le menu d'un fichier ou d'un dossier)",
        ),
        "search" => ("Search in the revisions", "Chercher dans les révisions"),
        "empty" => ("Nothing kept yet", "Rien n'est encore gardé"),
        "off" => (
            "The local history is off (Preferences › Plugins › Local History)",
            "L'historique local est désactivé (Préférences › Plugins › Historique local)",
        ),
        "revert" => ("Revert", "Restaurer"),
        "revert_ask" => (
            "Put the files back as they were then? What they hold now is kept in the history first.",
            "Remettre les fichiers comme ils étaient ? Ce qu'ils contiennent maintenant est d'abord gardé dans l'historique.",
        ),
        "reverted" => ("Put back", "Restauré"),
        "patch" => ("Save as patch…", "Enregistrer en patch…"),
        "label" => ("Put label", "Poser un label"),
        "label_hint" => ("Label name", "Nom du label"),
        "labelled" => ("Label put", "Label posé"),
        "auto_commit" => ("Commit", "Commit"),
        "now" => ("now", "maintenant"),
        "pick_revision" => (
            "Pick a revision: what changed since shows here, with an arrow to put each change back",
            "Choisissez une révision : ce qui a changé depuis s'affiche ici, avec une flèche pour rétablir chaque modification",
        ),
        "changed_since" => (
            "The file changed since the diff was shown: look again and retry",
            "Le fichier a changé depuis l'affichage du diff : regardez à nouveau et réessayez",
        ),
        "same" => (
            "No difference with the file now",
            "Aucune différence avec le fichier actuel",
        ),
        "gone" => (
            "That revision is no longer kept",
            "Cette révision n'est plus gardée",
        ),
        "days" => ("Keep the history for", "Garder l'historique pendant"),
        "days_help" => (
            "How long the editor keeps the earlier states of your files, in working days. Off keeps nothing.",
            "Combien de temps l'éditeur garde les états précédents de vos fichiers, en jours de travail. Désactivé ne garde rien.",
        ),
        "max_size" => ("Maximum size", "Taille maximale"),
        "max_size_help" => (
            "How much room the history takes on the disk. Over it, the oldest revisions go first.",
            "La place que l'historique prend sur le disque. Au-delà, les plus anciennes révisions partent d'abord.",
        ),
        "excluded" => ("Folders left out", "Dossiers exclus"),
        "excluded_help" => (
            "Names of folders, separated by commas (node_modules, target), or paths: nothing in them is kept.",
            "Noms de dossiers séparés par des virgules (node_modules, target), ou chemins : rien de ce qu'ils contiennent n'est gardé.",
        ),
        "not_saved" => (
            "The settings could not be saved",
            "Les réglages n'ont pas pu être enregistrés",
        ),
        _ => ("", ""),
    };
    if french {
        fr
    } else {
        en
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_text_exists_in_both_languages() {
        for key in [
            "title",
            "pick",
            "search",
            "empty",
            "off",
            "revert",
            "revert_ask",
            "reverted",
            "patch",
            "pick_revision",
            "changed_since",
            "label",
            "label_hint",
            "labelled",
            "auto_commit",
            "now",
            "same",
            "gone",
            "days",
            "days_help",
            "max_size",
            "max_size_help",
            "excluded",
            "excluded_help",
            "not_saved",
        ] {
            assert!(
                !super::t(false, key).is_empty() && !super::t(true, key).is_empty(),
                "{key}"
            );
        }
    }
}
