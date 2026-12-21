import { defineMessages } from "../define";

/** Pictures joined to a message, for the models that can look at them, or change them. */
export default defineMessages({
  en: {
    add: "Join pictures (you can also paste them, or drop them here)",
    addToChange: "Join pictures to change (you can also paste them, or drop them here)",
    drop: "Drop your pictures here",
    remove: "Remove this picture",
    joined: "Joined picture",
    reading: "Reading the picture…",
    onlyPictures: "Only pictures can be joined to a message.",
    tooMany: "A message can have {count} pictures at most.",
    unreadable: "{name} can't be read as a picture.",
    // Why the message can't go yet.
    blind: "This model can't read pictures: choose another one, or remove them.",
    lacks: "This model needs one more file to read pictures ({size}).",
    download: "Download",
    reload: "This model has to be loaded again before it can read pictures.",
    reloadButton: "Load it again",
    failed: "llama.cpp could not use the file this model reads pictures with. A newer version may.",
    // The same, for a model that makes pictures.
    cannotChange:
      "This model only makes pictures from words. FLUX.2 klein, FLUX.3 klein and Qwen Image 2.1 can also change yours.",
    lacksToChange: "This model needs one more file to change pictures ({size}).",
    reloadToChange: "This model has to be loaded again before it can change pictures.",
    failedToChange:
      "stable-diffusion.cpp could not use the file this model changes pictures with. A newer version may.",
    // On models.
    sees: "Reads pictures",
    seesHint: "You can show it pictures: join them to your message",
    changes: "Changes pictures",
    changesHint: "Join a picture to your message, and say what to change",
  },
  fr: {
    add: "Joindre des images (vous pouvez aussi les coller, ou les déposer ici)",
    addToChange: "Joindre des images à modifier (vous pouvez aussi les coller, ou les déposer ici)",
    drop: "Déposez vos images ici",
    remove: "Retirer cette image",
    joined: "Image jointe",
    reading: "Lecture de l'image…",
    onlyPictures: "Seules des images peuvent être jointes à un message.",
    tooMany: "Un message peut avoir {count} images au maximum.",
    unreadable: "Impossible de lire {name} comme une image.",
    blind: "Ce modèle ne sait pas lire les images : choisissez-en un autre, ou retirez-les.",
    lacks: "Il manque un fichier à ce modèle pour lire les images ({size}).",
    download: "Télécharger",
    reload: "Ce modèle doit être rechargé avant de pouvoir lire les images.",
    reloadButton: "Le recharger",
    failed: "llama.cpp n'a pas pu se servir du fichier qui permet à ce modèle de lire les images. Une version plus récente y arrivera peut-être.",
    cannotChange:
      "Ce modèle crée seulement des images à partir de mots. FLUX.2 klein, FLUX.3 klein et Qwen Image 2.1 savent aussi modifier les vôtres.",
    lacksToChange: "Il manque un fichier à ce modèle pour modifier des images ({size}).",
    reloadToChange: "Ce modèle doit être rechargé avant de pouvoir modifier des images.",
    failedToChange:
      "stable-diffusion.cpp n'a pas pu se servir du fichier qui permet à ce modèle de modifier des images. Une version plus récente y arrivera peut-être.",
    sees: "Lit les images",
    seesHint: "Vous pouvez lui montrer des images : joignez-les à votre message",
    changes: "Modifie les images",
    changesHint: "Joignez une image à votre message, et dites ce qu'il faut changer (l'anglais est mieux compris)",
  },
  es: {
    add: "Adjuntar imágenes (también puedes pegarlas o soltarlas aquí)",
    addToChange: "Adjuntar imágenes para modificarlas (también puedes pegarlas o soltarlas aquí)",
    drop: "Suelta tus imágenes aquí",
    remove: "Quitar esta imagen",
    joined: "Imagen adjunta",
    reading: "Leyendo la imagen…",
    onlyPictures: "Solo se pueden adjuntar imágenes a un mensaje.",
    tooMany: "Un mensaje puede tener {count} imágenes como máximo.",
    unreadable: "No se puede leer {name} como imagen.",
    blind: "Este modelo no sabe leer imágenes: elige otro, o quítalas.",
    lacks: "A este modelo le falta un archivo para leer imágenes ({size}).",
    download: "Descargar",
    reload: "Hay que volver a cargar este modelo para que pueda leer imágenes.",
    reloadButton: "Volver a cargarlo",
    failed: "llama.cpp no pudo usar el archivo con el que este modelo lee imágenes. Quizá una versión más reciente pueda.",
    cannotChange:
      "Este modelo solo crea imágenes a partir de palabras. FLUX.2 klein, FLUX.3 klein y Qwen Image 2.1 también saben modificar las tuyas.",
    lacksToChange: "A este modelo le falta un archivo para modificar imágenes ({size}).",
    reloadToChange: "Hay que volver a cargar este modelo para que pueda modificar imágenes.",
    failedToChange:
      "stable-diffusion.cpp no pudo usar el archivo con el que este modelo modifica imágenes. Quizá una versión más reciente pueda.",
    sees: "Lee imágenes",
    seesHint: "Puedes mostrarle imágenes: adjúntalas a tu mensaje",
    changes: "Modifica imágenes",
    changesHint: "Adjunta una imagen a tu mensaje y di qué hay que cambiar (el inglés se entiende mejor)",
  },
});
