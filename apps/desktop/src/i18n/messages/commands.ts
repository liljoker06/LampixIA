import { defineMessages } from "../define";

/** The commands the model runs in the project: the steps above an answer, and those allowed, in Settings. */
export default defineMessages({
  en: {
    // The steps above an answer
    running: "Running {command}…",
    ran: "Ran {command}",
    failed: "Couldn't run {command}",
    rejected: "Not run: {command}",
    asks: "Asks to run {command}",
    exit: "exit {code}",
    exitHint: "How the command ended: 0 means that all went well, another number that it reported a problem.",
    timedOut: "stopped, it took too long",
    interrupted: "stopped before the end",
    allowed: "allowed",
    allowedHint: "It ran without asking: you allowed this command in this project.",
    inFolder: "In the folder {folder}",
    inRoot: "In the project folder",
    output: "What the command wrote",
    noOutput: "It wrote nothing.",
    cut: "The beginning is not shown.",

    // The summary line
    runs_one: "{count} command",
    runs_other: "{count} commands",

    // A command waiting for the user
    wantsRun: "Run this command?",
    approvalHint: "Nothing runs until you accept.",
    run: "Run",
    refuse: "Don't run",
    runAll: "Run everything in this answer",
    runAllHint: "Run it, and the next commands of this answer and its sub-agents, without asking again. Only one that could erase files outside the project would still ask.",
    always: "Always allow in this project",
    alwaysHint: "Run it, and never ask again for this exact command in this project. You can undo this in Settings.",

    // Settings
    title: "Allowed commands",
    intro:
      "Commands you chose to “Always allow in this project”: they run without asking, whatever the mode. For the others, the mode decides.",
    none: "No command is allowed yet.",
    forget: "Ask again before running this command",
  },
  fr: {
    running: "Lance {command}…",
    ran: "A lancé {command}",
    failed: "Impossible de lancer {command}",
    rejected: "Commande non lancée : {command}",
    asks: "Demande à lancer {command}",
    exit: "code {code}",
    exitHint: "La fin de la commande : 0 veut dire que tout s'est bien passé, un autre nombre qu'elle a signalé un problème.",
    timedOut: "arrêtée, elle durait trop longtemps",
    interrupted: "arrêtée avant la fin",
    allowed: "autorisée",
    allowedHint: "Lancée sans vous demander : vous avez autorisé cette commande dans ce projet.",
    inFolder: "Dans le dossier {folder}",
    inRoot: "Dans le dossier du projet",
    output: "Ce que la commande a écrit",
    noOutput: "Elle n'a rien écrit.",
    cut: "Le début n'est pas affiché.",

    runs_one: "{count} commande",
    runs_other: "{count} commandes",

    wantsRun: "Lancer cette commande ?",
    approvalHint: "Rien n'est lancé tant que vous n'avez pas accepté.",
    run: "Lancer",
    refuse: "Ne pas lancer",
    runAll: "Tout lancer pour cette réponse",
    runAllHint: "La lancer, ainsi que les prochaines commandes de cette réponse et de ses sous-agents, sans vous redemander. Seule une commande qui pourrait effacer des fichiers hors du projet demanderait encore.",
    always: "Toujours autoriser dans ce projet",
    alwaysHint:
      "La lancer, et ne plus jamais vous demander pour cette commande exacte dans ce projet. Vous pouvez revenir en arrière dans les Paramètres.",

    title: "Commandes autorisées",
    intro:
      "Les commandes où vous avez choisi « Toujours autoriser dans ce projet » : elles se lancent sans demander, quel que soit le mode. Pour les autres, c'est le mode qui décide.",
    none: "Aucune commande autorisée pour l'instant.",
    forget: "Me demander à nouveau avant de lancer cette commande",
  },
  es: {
    running: "Ejecutando {command}…",
    ran: "Ha ejecutado {command}",
    failed: "No se pudo ejecutar {command}",
    rejected: "Comando no ejecutado: {command}",
    asks: "Pide ejecutar {command}",
    exit: "código {code}",
    exitHint: "Cómo terminó el comando: 0 significa que todo fue bien; otro número, que avisó de un problema.",
    timedOut: "detenido, tardaba demasiado",
    interrupted: "detenido antes de terminar",
    allowed: "permitido",
    allowedHint: "Se ejecutó sin preguntarte: permitiste este comando en este proyecto.",
    inFolder: "En la carpeta {folder}",
    inRoot: "En la carpeta del proyecto",
    output: "Lo que escribió el comando",
    noOutput: "No escribió nada.",
    cut: "No se muestra el principio.",

    runs_one: "{count} comando",
    runs_other: "{count} comandos",

    wantsRun: "¿Ejecutar este comando?",
    approvalHint: "No se ejecuta nada hasta que aceptes.",
    run: "Ejecutar",
    refuse: "No ejecutar",
    runAll: "Ejecutar todo en esta respuesta",
    runAllHint: "Ejecutarlo, junto con los próximos comandos de esta respuesta y de sus subagentes, sin volver a preguntarte. Solo preguntaría uno que pudiera borrar archivos fuera del proyecto.",
    always: "Permitir siempre en este proyecto",
    alwaysHint:
      "Ejecutarlo y no volver a preguntarte por este comando exacto en este proyecto. Puedes deshacerlo en Ajustes.",

    title: "Comandos permitidos",
    intro:
      "Los comandos que elegiste «Permitir siempre en este proyecto»: se ejecutan sin preguntar, sea cual sea el modo. Para los demás, decide el modo.",
    none: "Todavía no hay comandos permitidos.",
    forget: "Volver a preguntar antes de ejecutar este comando",
  },
});
