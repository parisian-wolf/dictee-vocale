import { describe, expect, mock, test } from 'claude-code/testing'
import { enlever } from './enlever'

describe('enlever', () => {
  test('retire la commande finale seulement', async () => {
    expect(enlever('Corrige le bug. Envoyer, envoyer, envoyer.')).toBe('Corrige le bug.')
    expect(enlever('fais ça envoyé ENVOYEZ envoyées !')).toBe('fais ça')
    expect(enlever('envoyer envoyer envoyer')).toBe('')
    expect(enlever('envoyer le mail demain')).toBe(null)
    expect(enlever("merci de l'envoyer envoyer envoyer envoyer")).toBe("merci de l'envoyer")
    expect(enlever('il faut renvoyer')).toBe(null)
    expect(enlever('a envoyer b envoyer')).toBe('a envoyer b')
  })
})

// Faux assistant et faux moteur sous le mod.
function monde(on: any, brouillon: string | null) {
  const clock = mock.clock(on)
  const vu = { faire: [] as string[], ecouter: [] as unknown[], envois: [] as string[], avortes: 0 }
  const file: string[] = []
  let reveil: (() => void) | null = null
  const emettre = (m: object) => {
    file.push(`${JSON.stringify(m)}\n`)
    reveil?.()
  }
  on('command.register', () => ({ value: { command: 'mains-libres' } }))
  on('session.start', (_: unknown, e: any) => ({ cwd: e.cwd }))
  on('command.run', () => ({}))
  on('ui.status', () => ({ value: undefined }))
  on('ui.toast', () => ({ value: undefined }))
  on('process.open', () => ({ value: { token: 'enfant' } }))
  on('process.close', () => ({ value: undefined }))
  on('process.send', (_: unknown, e: any) => {
    const m = JSON.parse(e.text)
    if ('ecouter' in m) vu.ecouter.push(m.ecouter)
    else {
      vu.faire.push(m.faire)
      const ok = m.faire !== 'lire_brouillon' || brouillon !== null
      emettre({ id: m.id, ok, texte: brouillon ?? undefined })
    }
    return { value: undefined }
  })
  on('process.read', async () => {
    while (file.length === 0) await new Promise<void>(r => (reveil = r))
    return { value: { stream: 'stdout', text: file.shift() } }
  })
  on('prompt.read', () => ({ value: { text: '', cursor: 0 } }))
  on('prompt.submit', (_: unknown, e: any) => {
    vu.envois.push(e.text)
    return { text: e.text }
  })
  on('turn.start', (_: unknown, e: any) => ({ turnId: e.turnId }))
  on('turn.complete', () => ({ text: '' }))
  on('turn.abort', () => {
    vu.avortes++
    return { value: undefined }
  })
  const avancer = async (ms = 10_000) => {
    for (let t = 0; t < ms; t += 100) await clock.advance(100)
  }

  return { vu, emettre, avancer }
}

const activer = async ($: any, avancer: () => Promise<void>) => {
  await $.session.start({ cwd: '/', surface: 'desktop', isInteractive: true })
  await $.command.run({ command: 'mains-libres', args: '' })
  await avancer()
}

test('inactif par défaut', async ($, on) => {
  const m = monde(on, 'x envoyer')
  await $.session.start({ cwd: '/', surface: 'desktop', isInteractive: true })
  await $.turn.start({ text: 'x', turnId: 't' })
  await $.turn.complete({ turnId: 't', answer: 'ok', durationMs: 1, isAborted: false, reason: 'answer' })
  await m.avancer(2000)
  expect(m.vu.faire).toEqual([])
})

test('envoyer : retire la commande et soumet', async ($, on) => {
  const m = monde(on, 'bonjour envoyer envoyer envoyer')
  await activer($, m.avancer)
  expect(m.vu.faire).toEqual(['etat', 'ouvrir_dictee'])
  m.emettre({ commande: 'envoyer' })
  await m.avancer()
  expect(m.vu.envois).toEqual(['bonjour'])
  expect(m.vu.faire).toContain('vider_brouillon')
})

test('brouillon illisible : rien envoyé, dictée rouverte', async ($, on) => {
  const m = monde(on, null)
  await activer($, m.avancer)
  m.emettre({ commande: 'envoyer' })
  await m.avancer()
  expect(m.vu.envois).toEqual([])
  expect(m.vu.faire).not.toContain('vider_brouillon')
  expect(m.vu.faire.at(-1)).toBe('ouvrir_dictee')
})

test('ta gueule pendant le travail : avorte et rouvre une fois', async ($, on) => {
  const m = monde(on, '')
  await activer($, m.avancer)
  await $.turn.start({ text: 'x', turnId: 't' })
  await m.avancer(500)
  expect(m.vu.ecouter.at(-1)).toBe('ta_gueule')
  m.vu.faire.length = 0
  m.emettre({ commande: 'ta_gueule' })
  await m.avancer(1000)
  await $.turn.complete({ turnId: 't', answer: '', durationMs: 1, isAborted: true, reason: 'aborted' })
  await m.avancer(1000)
  expect(m.vu.avortes).toBe(1)
  expect(m.vu.faire).toEqual(['ouvrir_dictee'])
})

test('ta gueule pendant la lecture : coupe ; la fin tardive est ignorée', async ($, on) => {
  const m = monde(on, '')
  await activer($, m.avancer)
  await $.turn.start({ text: 'x', turnId: 't' })
  await m.avancer(500)
  await $.turn.complete({ turnId: 't', answer: 'fait', durationMs: 1, isAborted: false, reason: 'answer' })
  await m.avancer(2000)
  expect(m.vu.faire.at(-1)).toBe('lire_reponse')
  m.vu.faire.length = 0
  m.emettre({ commande: 'ta_gueule' })
  await m.avancer(1000)
  m.emettre({ evenement: 'lecture_finie' })
  await m.avancer(1000)
  expect(m.vu.faire).toEqual(['couper_lecture', 'ouvrir_dictee'])
  expect(m.vu.avortes).toBe(0)
})

test('activé pendant un tour : pas de dictée avant sa fin', async ($, on) => {
  const m = monde(on, '')
  await $.session.start({ cwd: '/', surface: 'desktop', isInteractive: true })
  await $.turn.start({ text: 'x', turnId: 't' })
  await ($ as any).command.run({ command: 'mains-libres', args: '' })
  await m.avancer()
  expect(m.vu.faire).toEqual(['etat'])
  expect(m.vu.ecouter.at(-1)).toBe('ta_gueule')
  await $.turn.complete({ turnId: 't', answer: '', durationMs: 1, isAborted: false, reason: 'answer' })
  await m.avancer()
  expect(m.vu.faire).toEqual(['etat', 'ouvrir_dictee'])
})
