import { defineMessages } from "../define";

/** The Settings page: language and Hugging Face token. */
export default defineMessages({
  en: {
    title: "Settings",

    languageTitle: "Language",
    languageHint: "LampixIA's menus and messages use this language. The model always answers in the language you write in.",

    hfTitle: "Hugging Face token",
    hfIntro:
      "Optional. It's only needed for gated models, whose authors ask you to accept their terms on Hugging Face. Every other model downloads without an account.",
    loadError: "Couldn't read the token status: {error}",
    storedIn: "Stored in {keychain}, never in LampixIA's files, and only ever sent to huggingface.co.",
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

    languageTitle: "Langue",
    languageHint:
      "Les menus et les messages de LampixIA s'affichent dans cette langue. Le modèle, lui, répond toujours dans la langue dans laquelle vous lui écrivez.",

    hfTitle: "Jeton Hugging Face",
    hfIntro:
      "Facultatif. Il ne sert qu'aux modèles à accès restreint, dont l'auteur demande d'accepter des conditions sur Hugging Face. Tous les autres modèles se téléchargent sans compte.",
    loadError: "Impossible de lire l'état du jeton : {error}",
    storedIn: "Rangé dans {keychain}, jamais dans les fichiers de LampixIA, et envoyé uniquement à huggingface.co.",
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

    languageTitle: "Idioma",
    languageHint:
      "Los menús y mensajes de LampixIA se muestran en este idioma. El modelo, en cambio, siempre responde en el idioma en que le escribes.",

    hfTitle: "Token de Hugging Face",
    hfIntro:
      "Opcional. Solo hace falta para los modelos de acceso restringido, cuyos autores piden aceptar sus condiciones en Hugging Face. Todos los demás modelos se descargan sin cuenta.",
    loadError: "No se pudo leer el estado del token: {error}",
    storedIn: "Se guarda en {keychain}, nunca en los archivos de LampixIA, y solo se envía a huggingface.co.",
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
