import { defineMessages } from "../define";

/** The Settings page: its menu and search, the language, the answers, the Hugging Face token, about. */
export default defineMessages({
  en: {
    title: "Settings",

    search: "Search the settings…",
    clearSearch: "Clear the search",
    nothingFound: "No setting matches “{query}”.",
    nothingFoundHint: "Try a shorter word, or browse the categories.",
    general: "General",
    conversations: "Conversations",
    models: "Models and storage",
    web: "Web and versions",
    projects: "Projects",
    about: "About",

    answersTitle: "Answers",
    answersIntro: "How the model works on your messages. The buttons under the message box change the same settings.",
    useWeb: "Use the web",
    useWebHint: "The model may search the web and read pages when it needs to.",
    useFiles: "Use the project's files",
    useFilesHint: "In a project, the model may read the files, change them and run commands, as the mode below allows.",
    compactHint:
      "Just before a conversation fills the model's context, its beginning is summarised for the model. You keep all your messages.",

    aboutTitle: "About Djinio",
    aboutIntro: "Free and open source. No account, no server of its own, no telemetry: your conversations stay on this computer.",
    createdBy: "Created by",
    privacyPolicy: "Privacy: what leaves your computer, and when",
    sourceCode: "Source code",
    reportProblem: "Report a problem",
    license: "GPL-3.0 license",

    languageTitle: "Language",
    languageHint: "Djinio's menus and messages use this language. The model always answers in the language you write in.",

    hfTitle: "Hugging Face token",
    hfIntro:
      "Optional. It's only needed for gated models, whose authors ask you to accept their terms on Hugging Face. Every other model downloads without an account.",
    loadError: "Couldn't read the token status: {error}",
    storedIn: "Stored in {keychain}, never in Djinio's files, and only ever sent to huggingface.co.",
    readOnly: "A read-only (“Read”) token is enough. Create one at",
    acceptTerms: "Even with the token, you still have to accept the terms of each gated model on its Hugging Face page.",
    readingKeychain: "Reading the keychain…",
    removed: "Hugging Face token removed.",
    signedInAs: "Signed in as {user}",
    saved: "Token saved",
    none: "No token",
    remove: "Remove token",
    savedToastUser: "Token saved: signed in as {user}.",
    savedToast: "Token saved.",
    replace: "Replace the token",
    accessToken: "Access token",
    hide: "Hide",
    show: "Show",
    checkAndSave: "Check and save",

    keychainWindows: "Windows Credential Manager",
    keychainMac: "the macOS Keychain",
    keychainLinux: "the system keyring (Secret Service)",
    keychainAny: "the system keychain (Windows Credential Manager, macOS Keychain or Secret Service on Linux)",
  },
  fr: {
    title: "Paramètres",

    search: "Rechercher un paramètre…",
    clearSearch: "Effacer la recherche",
    nothingFound: "Aucun paramètre ne correspond à « {query} ».",
    nothingFoundHint: "Essayez un mot plus court, ou parcourez les catégories.",
    general: "Général",
    conversations: "Conversations",
    models: "Modèles et stockage",
    web: "Web et versions",
    projects: "Projets",
    about: "À propos",

    answersTitle: "Réponses",
    answersIntro:
      "La façon dont le modèle traite vos messages. Les boutons sous la zone de message changent les mêmes réglages.",
    useWeb: "Utiliser le web",
    useWebHint: "Le modèle peut chercher sur le web et lire des pages quand il en a besoin.",
    useFiles: "Utiliser les fichiers du projet",
    useFilesHint: "Dans un projet, le modèle peut lire les fichiers, les modifier et lancer des commandes, selon le mode choisi ci-dessous.",
    compactHint:
      "Juste avant qu'une conversation remplisse le contexte du modèle, son début est résumé pour le modèle. Vous gardez tous vos messages.",

    aboutTitle: "À propos de Djinio",
    aboutIntro: "Libre et gratuit. Pas de compte, pas de serveur à nous, pas de télémétrie : vos conversations restent sur cet ordinateur.",
    createdBy: "Créé par",
    privacyPolicy: "Confidentialité : ce qui sort de votre ordinateur, et quand",
    sourceCode: "Code source",
    reportProblem: "Signaler un problème",
    license: "Licence GPL-3.0",

    languageTitle: "Langue",
    languageHint:
      "Les menus et les messages de Djinio s'affichent dans cette langue. Le modèle, lui, répond toujours dans la langue dans laquelle vous lui écrivez.",

    hfTitle: "Jeton Hugging Face",
    hfIntro:
      "Facultatif. Il ne sert qu'aux modèles à accès restreint, dont l'auteur demande d'accepter des conditions sur Hugging Face. Tous les autres modèles se téléchargent sans compte.",
    loadError: "Impossible de lire l'état du jeton : {error}",
    storedIn: "Rangé dans {keychain}, jamais dans les fichiers de Djinio, et envoyé uniquement à huggingface.co.",
    readOnly: "Un jeton en lecture seule (« Read ») suffit. Créez-le sur",
    acceptTerms:
      "Avec le jeton, il faut encore accepter les conditions de chaque modèle à accès restreint sur sa page Hugging Face.",
    readingKeychain: "Lecture du trousseau…",
    removed: "Jeton Hugging Face retiré.",
    signedInAs: "Connecté en tant que {user}",
    saved: "Jeton enregistré",
    none: "Aucun jeton",
    remove: "Retirer le jeton",
    savedToastUser: "Jeton enregistré : connecté en tant que {user}.",
    savedToast: "Jeton enregistré.",
    replace: "Remplacer le jeton",
    accessToken: "Jeton d'accès",
    hide: "Masquer",
    show: "Afficher",
    checkAndSave: "Vérifier et enregistrer",

    keychainWindows: "le Gestionnaire d'identification de Windows",
    keychainMac: "le trousseau de macOS",
    keychainLinux: "le trousseau du système (Secret Service)",
    keychainAny:
      "le trousseau du système (Gestionnaire d'identification de Windows, trousseau de macOS ou Secret Service sous Linux)",
  },
  es: {
    title: "Ajustes",

    search: "Buscar un ajuste…",
    clearSearch: "Borrar la búsqueda",
    nothingFound: "Ningún ajuste coincide con «{query}».",
    nothingFoundHint: "Prueba con una palabra más corta o recorre las categorías.",
    general: "General",
    conversations: "Conversaciones",
    models: "Modelos y almacenamiento",
    web: "Web y versiones",
    projects: "Proyectos",
    about: "Acerca de",

    answersTitle: "Respuestas",
    answersIntro: "Cómo trabaja el modelo con tus mensajes. Los botones bajo el cuadro de mensaje cambian los mismos ajustes.",
    useWeb: "Usar la web",
    useWebHint: "El modelo puede buscar en la web y leer páginas cuando lo necesita.",
    useFiles: "Usar los archivos del proyecto",
    useFilesHint: "En un proyecto, el modelo puede leer los archivos, cambiarlos y ejecutar comandos, según el modo elegido abajo.",
    compactHint:
      "Justo antes de que una conversación llene el contexto del modelo, su principio se resume para el modelo. Tú conservas todos tus mensajes.",

    aboutTitle: "Acerca de Djinio",
    aboutIntro: "Libre y gratuito. Sin cuenta, sin servidor propio, sin telemetría: tus conversaciones se quedan en este ordenador.",
    createdBy: "Creado por",
    privacyPolicy: "Privacidad: qué sale de tu ordenador, y cuándo",
    sourceCode: "Código fuente",
    reportProblem: "Informar de un problema",
    license: "Licencia GPL-3.0",

    languageTitle: "Idioma",
    languageHint:
      "Los menús y mensajes de Djinio se muestran en este idioma. El modelo, en cambio, siempre responde en el idioma en que le escribes.",

    hfTitle: "Token de Hugging Face",
    hfIntro:
      "Opcional. Solo hace falta para los modelos de acceso restringido, cuyos autores piden aceptar sus condiciones en Hugging Face. Todos los demás modelos se descargan sin cuenta.",
    loadError: "No se pudo leer el estado del token: {error}",
    storedIn: "Se guarda en {keychain}, nunca en los archivos de Djinio, y solo se envía a huggingface.co.",
    readOnly: "Basta con un token de solo lectura («Read»). Créalo en",
    acceptTerms:
      "Aun con el token, tienes que aceptar las condiciones de cada modelo de acceso restringido en su página de Hugging Face.",
    readingKeychain: "Leyendo el llavero…",
    removed: "Token de Hugging Face eliminado.",
    signedInAs: "Conectado como {user}",
    saved: "Token guardado",
    none: "Sin token",
    remove: "Quitar el token",
    savedToastUser: "Token guardado: conectado como {user}.",
    savedToast: "Token guardado.",
    replace: "Reemplazar el token",
    accessToken: "Token de acceso",
    hide: "Ocultar",
    show: "Mostrar",
    checkAndSave: "Verificar y guardar",

    keychainWindows: "el Administrador de credenciales de Windows",
    keychainMac: "el Llavero de macOS",
    keychainLinux: "el llavero del sistema (Secret Service)",
    keychainAny:
      "el llavero del sistema (Administrador de credenciales de Windows, Llavero de macOS o Secret Service en Linux)",
  },
});
