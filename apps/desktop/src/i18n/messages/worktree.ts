import { defineMessages } from "../define";

/** A thread's own git worktree: side panel section, diff view, dialogs, badge, setting. */
export default defineMessages({
  en: {
    title: "Worktree",
    intro: "Work on a separate branch: the model's changes stay apart until you merge them.",
    explain:
      "A worktree is a second checkout of your repository, in a folder of its own, on a branch of its own. Your own checkout isn't touched.",
    create: "Create worktree",
    waitAnswer: "Available once the answer is over.",
    copyBranch: "Copy the branch name",
    base: "from {base}",
    ahead_one: "{count} commit ahead",
    ahead_other: "{count} commits ahead",
    behind_one: "{base} has {count} new commit",
    behind_other: "{base} has {count} new commits",
    noChanges: "No changes yet.",
    uncommitted_one: "{count} file not committed",
    uncommitted_other: "{count} files not committed",
    notCommitted: "Not committed yet",
    added: "Added",
    modified: "Modified",
    deleted: "Deleted",
    binary: "binary",
    viewDiff: "View the changes",
    openInEditor: "Open in editor",
    commit: "Commit…",
    merge: "Merge into {base}",
    remove: "Remove",
    commitFirst: "Commit the changes first: only commits are merged.",
    busy: "Another worktree action is in progress in this conversation.",

    commitTitle: "Commit the changes",
    commitBody_one: "{count} file will be committed on {branch}.",
    commitBody_other: "{count} files will be committed on {branch}.",
    commitMessage: "Message",
    commitAction: "Commit",
    committed: "Committed ({commit}).",
    defaultMessage: "Changes from Djinio",

    mergeConfirm:
      "Merge {branch} into {base}, in your checkout ({path})?\n\nYour checkout must be on {base}, with no uncommitted changes. Nothing is forced: if files conflict, the merge is undone.",
    merged: "Merged into {base} ({commit}).",
    upToDate: "{base} already has every commit of this branch.",
    conflicts:
      "The merge was undone: these files changed on both sides. Merge the branch yourself, or ask the model to rework them on top of {base}.",

    removeTitle: "Remove the worktree",
    removeBody: "Its folder is deleted. Your own checkout isn't touched.",
    removeUncommitted_one: "{count} file has changes that aren't committed: they will be lost.",
    removeUncommitted_other: "{count} files have changes that aren't committed: they will be lost.",
    deleteBranch: "Also delete the branch {branch}",
    unmerged_one: "{count} commit isn't merged into {base}: it will be lost.",
    unmerged_other: "{count} commits aren't merged into {base}: they will be lost.",
    branchKept: "Kept, you can merge it later or look at it with git.",
    removeChecking: "Checking what would be lost…",
    removeUnknown: "The worktree's state couldn't be read, so anything in it that isn't committed will be lost. {error}",
    unmergedUnknown: "Its commits couldn't be checked either: those that aren't merged into {base} will be lost.",
    removeAction: "Remove",
    discardAndRemove: "Discard and remove",

    diffTitle: "Changes on {branch}",
    allFiles: "All files",
    diffTruncated: "The diff is too long to show whole: it stops here.",
    diffEmpty: "No differences.",

    badgeTitle: "Works in a worktree, on the branch {branch}",

    settingsTitle: "Worktrees",
    settingsIntro:
      "A worktree is a second checkout of a repository, in a folder of its own, on a branch of its own: the model's changes stay apart until you merge them.",
    autoLabel: "New conversations in a git project start in a worktree",
    autoHint:
      "Applied when you send the first message: the branch is named after it. Conversations without a project, or in a folder that isn't a git repository, work as usual.",
    on: "On",
    off: "Off",
    where: "Worktrees are kept in Djinio's data folder, never inside your repository.",
    mergeSafe: "Merging happens in your checkout only when it is clean, and a conflict undoes the merge.",
    settingsError: "Couldn't read the setting: {error}",
    autoFailed: "Couldn't start the conversation in a worktree: {error} Send again to work in the project folder.",

    deleteAlso:
      "This conversation works in a worktree, on the branch {branch}. Remove the worktree too?\n\nIts folder is deleted; the branch is kept if it has commits not merged yet. Keep the worktree to come back to it with git (git worktree list).",
    removeToo: "Remove the worktree",
    keepIt: "Keep it",
    deleteDiscard_one:
      "{count} file of the worktree has changes that aren't committed: deleting the conversation with its worktree loses them.",
    deleteDiscard_other:
      "{count} files of the worktree have changes that aren't committed: deleting the conversation with its worktree loses them.",
    deleteUnknown:
      "The worktree's state couldn't be read: deleting the conversation with its worktree loses anything in it that isn't committed.\n\n{error}",
    discardAndDelete: "Discard and delete",
  },
  fr: {
    title: "Worktree",
    intro: "Travaillez sur une branche à part : les modifications du modèle restent séparées jusqu'à ce que vous les fusionniez.",
    explain:
      "Un worktree est une seconde copie de travail de votre dépôt, dans son propre dossier, sur sa propre branche. Votre copie de travail n'est pas touchée.",
    create: "Créer un worktree",
    waitAnswer: "Disponible une fois la réponse terminée.",
    copyBranch: "Copier le nom de la branche",
    base: "depuis {base}",
    ahead_one: "{count} commit d'avance",
    ahead_other: "{count} commits d'avance",
    behind_one: "{base} a {count} nouveau commit",
    behind_other: "{base} a {count} nouveaux commits",
    noChanges: "Aucune modification pour l'instant.",
    uncommitted_one: "{count} fichier non committé",
    uncommitted_other: "{count} fichiers non committés",
    notCommitted: "Pas encore committé",
    added: "Ajouté",
    modified: "Modifié",
    deleted: "Supprimé",
    binary: "binaire",
    viewDiff: "Voir les modifications",
    openInEditor: "Ouvrir dans l'éditeur",
    commit: "Committer…",
    merge: "Fusionner dans {base}",
    remove: "Supprimer",
    commitFirst: "Committez d'abord les modifications : seuls les commits sont fusionnés.",
    busy: "Une autre action sur le worktree est en cours dans cette conversation.",

    commitTitle: "Committer les modifications",
    commitBody_one: "{count} fichier sera committé sur {branch}.",
    commitBody_other: "{count} fichiers seront committés sur {branch}.",
    commitMessage: "Message",
    commitAction: "Committer",
    committed: "Committé ({commit}).",
    defaultMessage: "Modifications faites avec Djinio",

    mergeConfirm:
      "Fusionner {branch} dans {base}, dans votre copie de travail ({path}) ?\n\nVotre copie de travail doit être sur {base}, sans modification non committée. Rien n'est forcé : si des fichiers sont en conflit, la fusion est annulée.",
    merged: "Fusionné dans {base} ({commit}).",
    upToDate: "{base} a déjà tous les commits de cette branche.",
    conflicts:
      "La fusion a été annulée : ces fichiers ont changé des deux côtés. Fusionnez la branche vous-même, ou demandez au modèle de les reprendre à partir de {base}.",

    removeTitle: "Supprimer le worktree",
    removeBody: "Son dossier est supprimé. Votre copie de travail n'est pas touchée.",
    removeUncommitted_one: "{count} fichier a des modifications non committées : elles seront perdues.",
    removeUncommitted_other: "{count} fichiers ont des modifications non committées : elles seront perdues.",
    deleteBranch: "Supprimer aussi la branche {branch}",
    unmerged_one: "{count} commit n'est pas fusionné dans {base} : il sera perdu.",
    unmerged_other: "{count} commits ne sont pas fusionnés dans {base} : ils seront perdus.",
    branchKept: "Conservée, vous pourrez la fusionner plus tard ou l'examiner avec git.",
    removeChecking: "Vérification de ce qui serait perdu…",
    removeUnknown:
      "L'état du worktree n'a pas pu être lu : tout ce qui n'y est pas committé sera perdu. {error}",
    unmergedUnknown:
      "Ses commits n'ont pas pu être vérifiés non plus : ceux qui ne sont pas fusionnés dans {base} seront perdus.",
    removeAction: "Supprimer",
    discardAndRemove: "Abandonner et supprimer",

    diffTitle: "Modifications sur {branch}",
    allFiles: "Tous les fichiers",
    diffTruncated: "Le diff est trop long pour être affiché en entier : il s'arrête ici.",
    diffEmpty: "Aucune différence.",

    badgeTitle: "Travaille dans un worktree, sur la branche {branch}",

    settingsTitle: "Worktrees",
    settingsIntro:
      "Un worktree est une seconde copie de travail d'un dépôt, dans son propre dossier, sur sa propre branche : les modifications du modèle restent séparées jusqu'à ce que vous les fusionniez.",
    autoLabel: "Les nouvelles conversations d'un projet git démarrent dans un worktree",
    autoHint:
      "Appliqué à l'envoi du premier message : la branche porte son nom. Les conversations sans projet, ou dans un dossier qui n'est pas un dépôt git, fonctionnent comme d'habitude.",
    on: "Activé",
    off: "Désactivé",
    where: "Les worktrees sont rangés dans le dossier de données de Djinio, jamais dans votre dépôt.",
    mergeSafe:
      "La fusion se fait dans votre copie de travail seulement si elle est propre, et un conflit annule la fusion.",
    settingsError: "Impossible de lire le réglage : {error}",
    autoFailed:
      "Impossible de démarrer la conversation dans un worktree : {error} Envoyez de nouveau pour travailler dans le dossier du projet.",

    deleteAlso:
      "Cette conversation travaille dans un worktree, sur la branche {branch}. Supprimer aussi le worktree ?\n\nSon dossier est supprimé ; la branche est conservée si elle a des commits pas encore fusionnés. Gardez le worktree pour y revenir avec git (git worktree list).",
    removeToo: "Supprimer le worktree",
    keepIt: "Le garder",
    deleteDiscard_one:
      "{count} fichier du worktree a des modifications non committées : supprimer la conversation avec son worktree les fait perdre.",
    deleteDiscard_other:
      "{count} fichiers du worktree ont des modifications non committées : supprimer la conversation avec son worktree les fait perdre.",
    deleteUnknown:
      "L'état du worktree n'a pas pu être lu : supprimer la conversation avec son worktree fait perdre tout ce qui n'y est pas committé.\n\n{error}",
    discardAndDelete: "Abandonner et supprimer",
  },
  es: {
    title: "Worktree",
    intro: "Trabaja en una rama aparte: los cambios del modelo quedan separados hasta que los fusiones.",
    explain:
      "Un worktree es una segunda copia de trabajo de tu repositorio, en su propia carpeta y en su propia rama. Tu copia de trabajo no se toca.",
    create: "Crear un worktree",
    waitAnswer: "Disponible cuando termine la respuesta.",
    copyBranch: "Copiar el nombre de la rama",
    base: "desde {base}",
    ahead_one: "{count} commit por delante",
    ahead_other: "{count} commits por delante",
    behind_one: "{base} tiene {count} commit nuevo",
    behind_other: "{base} tiene {count} commits nuevos",
    noChanges: "Aún no hay cambios.",
    uncommitted_one: "{count} archivo sin commit",
    uncommitted_other: "{count} archivos sin commit",
    notCommitted: "Aún sin commit",
    added: "Añadido",
    modified: "Modificado",
    deleted: "Eliminado",
    binary: "binario",
    viewDiff: "Ver los cambios",
    openInEditor: "Abrir en el editor",
    commit: "Hacer commit…",
    merge: "Fusionar en {base}",
    remove: "Eliminar",
    commitFirst: "Haz commit de los cambios primero: solo se fusionan los commits.",
    busy: "Ya hay otra acción sobre el worktree en curso en esta conversación.",

    commitTitle: "Hacer commit de los cambios",
    commitBody_one: "Se hará commit de {count} archivo en {branch}.",
    commitBody_other: "Se hará commit de {count} archivos en {branch}.",
    commitMessage: "Mensaje",
    commitAction: "Hacer commit",
    committed: "Commit hecho ({commit}).",
    defaultMessage: "Cambios hechos con Djinio",

    mergeConfirm:
      "¿Fusionar {branch} en {base}, en tu copia de trabajo ({path})?\n\nTu copia de trabajo debe estar en {base}, sin cambios sin commit. No se fuerza nada: si hay archivos en conflicto, la fusión se deshace.",
    merged: "Fusionado en {base} ({commit}).",
    upToDate: "{base} ya tiene todos los commits de esta rama.",
    conflicts:
      "La fusión se deshizo: estos archivos cambiaron en ambos lados. Fusiona la rama tú mismo, o pide al modelo que los rehaga a partir de {base}.",

    removeTitle: "Eliminar el worktree",
    removeBody: "Su carpeta se elimina. Tu copia de trabajo no se toca.",
    removeUncommitted_one: "{count} archivo tiene cambios sin commit: se perderán.",
    removeUncommitted_other: "{count} archivos tienen cambios sin commit: se perderán.",
    deleteBranch: "Eliminar también la rama {branch}",
    unmerged_one: "{count} commit no está fusionado en {base}: se perderá.",
    unmerged_other: "{count} commits no están fusionados en {base}: se perderán.",
    branchKept: "Se conserva: podrás fusionarla más tarde o revisarla con git.",
    removeChecking: "Comprobando qué se perdería…",
    removeUnknown: "No se pudo leer el estado del worktree: se perderá todo lo que no tenga commit. {error}",
    unmergedUnknown:
      "Tampoco se pudieron comprobar sus commits: los que no estén fusionados en {base} se perderán.",
    removeAction: "Eliminar",
    discardAndRemove: "Descartar y eliminar",

    diffTitle: "Cambios en {branch}",
    allFiles: "Todos los archivos",
    diffTruncated: "El diff es demasiado largo para mostrarlo entero: se detiene aquí.",
    diffEmpty: "No hay diferencias.",

    badgeTitle: "Trabaja en un worktree, en la rama {branch}",

    settingsTitle: "Worktrees",
    settingsIntro:
      "Un worktree es una segunda copia de trabajo de un repositorio, en su propia carpeta y en su propia rama: los cambios del modelo quedan separados hasta que los fusiones.",
    autoLabel: "Las conversaciones nuevas de un proyecto git empiezan en un worktree",
    autoHint:
      "Se aplica al enviar el primer mensaje: la rama lleva su nombre. Las conversaciones sin proyecto, o en una carpeta que no es un repositorio git, funcionan como siempre.",
    on: "Activado",
    off: "Desactivado",
    where: "Los worktrees se guardan en la carpeta de datos de Djinio, nunca dentro de tu repositorio.",
    mergeSafe: "La fusión se hace en tu copia de trabajo solo si está limpia, y un conflicto deshace la fusión.",
    settingsError: "No se pudo leer el ajuste: {error}",
    autoFailed:
      "No se pudo empezar la conversación en un worktree: {error} Vuelve a enviar para trabajar en la carpeta del proyecto.",

    deleteAlso:
      "Esta conversación trabaja en un worktree, en la rama {branch}. ¿Eliminar también el worktree?\n\nSu carpeta se elimina; la rama se conserva si tiene commits sin fusionar. Conserva el worktree para volver a él con git (git worktree list).",
    removeToo: "Eliminar el worktree",
    keepIt: "Conservarlo",
    deleteDiscard_one:
      "{count} archivo del worktree tiene cambios sin commit: eliminar la conversación con su worktree los pierde.",
    deleteDiscard_other:
      "{count} archivos del worktree tienen cambios sin commit: eliminar la conversación con su worktree los pierde.",
    deleteUnknown:
      "No se pudo leer el estado del worktree: eliminar la conversación con su worktree pierde todo lo que no tenga commit.\n\n{error}",
    discardAndDelete: "Descartar y eliminar",
  },
});
