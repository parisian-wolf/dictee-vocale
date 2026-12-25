import type { EngineInterface, Register } from 'claude-code'
import { enlever } from './enlever'

type Etat = 'off' | 'dictee' | 'travail' | 'lecture'
type Reponse = { ok: boolean; texte?: string; erreur?: string }

const NOMS = { off: '', dictee: 'dictée', travail: 'au travail', lecture: 'lecture' }

let etat: Etat = 'off'
let tour = 0 // change à chaque transition : une suite d'actions périmée s'arrête
let tourClaude: string | null = null // tour en cours, suivi même mode coupé
let aide: Awaited<ReturnType<EngineInterface['process']['open']>>['token'] | null = null
let numero = 0
const attentes = new Map<number, (r: Reponse) => void>()

// Hors du hook : les suites longues ne doivent rien bloquer.
const plusTard = ($: EngineInterface, f: () => Promise<void>) => {
  $.clock.after(0, () => {
    void f().catch(erreur => $.ui.toast(`mains libres : ${String(erreur)}`))
  })
}

const envoyerLigne = async ($: EngineInterface, objet: object) => {
  if (aide) await $.process.send({ token: aide, text: `${JSON.stringify(objet)}\n` })
}

const demander = async ($: EngineInterface, faire: string): Promise<Reponse> => {
  const id = ++numero
  const reponse = new Promise<Reponse>(resoudre => attentes.set(id, resoudre))
  await envoyerLigne($, { id, faire })
  const delai = $.clock.sleep(30_000).then(() => ({ ok: false, erreur: 'pas de réponse' }))
  const r = await Promise.race([reponse, delai])
  attentes.delete(id)

  return r
}

const ecouter = ($: EngineInterface, commande: 'envoyer' | 'ta_gueule' | null) =>
  envoyerLigne($, { ecouter: commande })

const passer = ($: EngineInterface, nouveau: Etat) => {
  etat = nouveau
  $.ui.status(nouveau === 'off' ? undefined : `mains libres : ${NOMS[nouveau]}`)

  return ++tour
}

const rouvrir = async ($: EngineInterface) => {
  const moi = passer($, 'dictee')
  await ecouter($, null)
  const r = await demander($, 'ouvrir_dictee')
  if (moi !== tour) return
  if (!r.ok) $.ui.toast(`Dictée impossible à ouvrir : ${r.erreur}`)
  // Même en échec : la dictée ouverte à la main reste envoyable à la voix.
  await ecouter($, 'envoyer')
}

const lireBrouillon = async ($: EngineInterface) => {
  const { text } = await $.prompt.read()
  if (text !== '') return { texte: text, parAide: false }
  const r = await demander($, 'lire_brouillon')

  return r.ok ? { texte: r.texte ?? '', parAide: true } : null
}

const envoyer = async ($: EngineInterface) => {
  const moi = passer($, 'dictee')
  await ecouter($, null)
  const fermee = await demander($, 'fermer_dictee')
  if (moi !== tour) return
  if (!fermee.ok) {
    $.ui.toast(`Dictée impossible à fermer : ${fermee.erreur}`)

    return ecouter($, 'envoyer')
  }

  // La transcription peut arriver après la fermeture : on attend qu'elle se pose.
  let brouillon: Awaited<ReturnType<typeof lireBrouillon>> = null
  let stable = 0
  for (let essai = 0; essai < 25 && stable < 3; essai++) {
    await $.clock.sleep(300)
    const lu = await lireBrouillon($)
    if (moi !== tour) return
    const fini = lu !== null && enlever(lu.texte) !== null
    stable = fini && lu.texte === brouillon?.texte ? stable + 1 : 0
    brouillon = lu
  }

  const texte = brouillon && enlever(brouillon.texte)
  if (brouillon === null || texte === null) {
    $.ui.toast(
      brouillon === null
        ? 'Brouillon illisible : rien envoyé.'
        : 'Pas de « envoyer » à la fin du brouillon : rien envoyé.',
    )

    return rouvrir($)
  }
  if (texte === '') return rouvrir($)

  const videe = brouillon.parAide
    ? (await demander($, 'vider_brouillon')).ok
    : (await $.prompt.fill({ text: '' })).isFilled
  if (moi !== tour) return
  if (!videe) {
    $.ui.toast('Zone de saisie impossible à vider : rien envoyé.')

    return rouvrir($)
  }

  const parti = await $.prompt.submit({ text: texte, asUser: true })
  if (parti.drop !== undefined) {
    $.ui.toast('Message refusé, le voici dans la zone de saisie.')
    await $.prompt.fill({ text: texte })
    if (moi === tour) await rouvrir($)
  }
}

const lire = async ($: EngineInterface) => {
  const moi = passer($, 'lecture')
  await ecouter($, null)
  await $.clock.sleep(700) // le temps que le bouton de la réponse s'affiche
  if (moi !== tour) return
  const r = await demander($, 'lire_reponse')
  if (moi !== tour) return
  if (r.ok) return ecouter($, 'ta_gueule')
  $.ui.toast(`Lecture impossible : ${r.erreur}`)
  await rouvrir($)
}

const couper = async ($: EngineInterface) => {
  if (etat === 'lecture') {
    const moi = tour
    const r = await demander($, 'couper_lecture')
    if (moi !== tour) return
    if (!r.ok) return $.ui.toast(`Lecture impossible à couper : ${r.erreur}`)
    await rouvrir($)
  } else if (etat === 'travail' && tourClaude !== null) {
    const turnId = tourClaude
    tourClaude = null // le turn.complete de ce tour sera ignoré
    const moi = passer($, 'dictee')
    await ecouter($, null)
    await $.turn.abort({ turnId }).catch(() => $.ui.toast('Le tour était déjà fini.'))
    if (moi === tour) await rouvrir($)
  }
}

const arreter = async ($: EngineInterface) => {
  const avant = etat
  passer($, 'off')
  const token = aide
  if (!token) return
  await ecouter($, null)
  if (avant === 'lecture') await demander($, 'couper_lecture')
  if (avant === 'dictee') await demander($, 'fermer_dictee')
  aide = null
  await $.process.close({ token })
}

const recevoir = ($: EngineInterface, ligne: string) => {
  let m: Reponse & { id?: number; commande?: string; evenement?: string }
  try {
    m = JSON.parse(ligne)
  } catch {
    return
  }
  if (m.id !== undefined) attentes.get(m.id)?.(m)
  else if (etat === 'off') return
  else if (m.commande === 'envoyer' && etat === 'dictee') plusTard($, () => envoyer($))
  else if (m.commande === 'ta_gueule') plusTard($, () => couper($))
  else if (m.evenement === 'lecture_finie' && etat === 'lecture') plusTard($, () => rouvrir($))
  else if (m.erreur) $.ui.toast(`mains libres : ${m.erreur}`)
}

const ecouterAide = async ($: EngineInterface, token: NonNullable<typeof aide>) => {
  let reste = ''
  let cause = '' // dernière ligne d'erreur du compagnon, pour le diagnostic
  try {
    for (;;) {
      const morceau = await $.process.read({ token })
      if ('exit' in morceau) break
      if (!('text' in morceau)) continue
      if (morceau.stream === 'stderr') {
        cause = morceau.text.trim().split('\n').pop() ?? cause
        continue
      }
      const lignes = (reste + morceau.text).split('\n')
      reste = lignes.pop() ?? ''
      for (const ligne of lignes) recevoir($, ligne)
    }
  } catch {
    // jeton fermé ou enfant perdu : traité ci-dessous
  }
  if (aide !== token) return // arrêt voulu
  aide = null
  for (const resoudre of attentes.values()) resoudre({ ok: false, erreur: 'assistant arrêté' })
  passer($, 'off')
  $.ui.toast(`L'assistant vocal s'est arrêté. ${cause}`)
}

const demarrer = async ($: EngineInterface) => {
  try {
    const enfant = await $.process.open({
      argv: [`${$.plugin.root}/compagnon/mains-libres.exe`],
    })
    aide = enfant.token
    const token = enfant.token
    plusTard($, () => ecouterAide($, token))
  } catch {
    passer($, 'off')

    return $.ui.toast("L'assistant ne démarre pas (Windows x64 seulement ; antivirus ?).")
  }
  const r = await demander($, 'etat')
  if (!aide) return
  if (!r.ok) {
    $.ui.toast(`L'assistant ne répond pas : ${r.erreur}`)

    return arreter($)
  }
  // Activé pendant un tour : la dictée attendra sa fin.
  if (tourClaude !== null) {
    passer($, 'travail')

    return ecouter($, 'ta_gueule')
  }
  await rouvrir($)
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await $.command.register({
      name: 'mains-libres',
      description: 'Activer ou couper le mode mains libres (voix)',
    })

    return next(e)
  })

  on('command.run', { command: 'mains-libres' }, async $ => {
    if (etat !== 'off') {
      await arreter($)

      return { text: 'Mains libres coupé.' }
    }
    passer($, 'dictee')
    plusTard($, () => demarrer($))

    return { text: 'Mains libres activé.' }
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) tourClaude = e.turnId
    if (etat !== 'off' && e.agentId === undefined) {
      const avant = etat
      passer($, 'travail')
      plusTard($, async () => {
        await ecouter($, 'ta_gueule')
        // Tour lancé au clavier : ne pas laisser la dictée ni la lecture ouvertes.
        if (avant === 'lecture') await demander($, 'couper_lecture')
        if (avant === 'dictee') await demander($, 'fermer_dictee')
      })
    }

    return next(e)
  })

  on('turn.complete', ($, e, next) => {
    if (etat === 'travail' && e.agentId === undefined && e.turnId === tourClaude) {
      tourClaude = null
      const muet = e.isAborted || e.reason === 'aborted' || e.answer.trim() === ''
      passer($, muet ? 'dictee' : 'lecture')
      plusTard($, () => (muet ? rouvrir($) : lire($)))
    }
    if (e.turnId === tourClaude) tourClaude = null

    return next(e)
  })
}
