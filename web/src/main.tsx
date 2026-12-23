import { useCallback, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { ChevronDown, FolderClock, Gauge, Pause, Play, Plus, StepForward, X } from 'lucide-react'
import { type Table, ApiError, defaults, api } from './model'
import { Brand } from './Art'
import { Board } from './Board'
import { RuleSettings } from './Rules'
import { Standings } from './Competition'
import { Sidebar } from './Sidebar'
import { Archives, Modal, type ModalKind, type Recent, Settlement, Setup } from './Dialogs'
import './style.css'

const speeds = [
  ['慢速', 1500],
  ['标准', 700],
  ['快速', 200],
  ['瞬间', 0],
] as const
const recent = (): Recent[] => JSON.parse(localStorage.getItem('tables') || '[]')
function remember(t: Table) {
  const item: Recent = {
    id: t.game_id,
    config: t.session.config,
    players: t.session.players,
    round: t.session.round,
    at: Date.now(),
    rev: t.rev,
    ended: !!t.outcome,
  }
  localStorage.setItem(
    'tables',
    JSON.stringify([item, ...recent().filter((r) => r.id !== t.game_id)].slice(0, 50)),
  )
}
type Review = { at: number; full: boolean }
function App() {
  const [live, setLive] = useState<Table>()
  const [review, setReview] = useState<Review | null>(null)
  const [past, setPast] = useState<Table>()
  const [playing, play] = useState(false)
  const [paused, pause] = useState(localStorage.getItem('paused') === 'true')
  const [speed, changeSpeed] = useState(Number(localStorage.getItem('speed') ?? 1))
  const [modal, open] = useState<ModalKind>(null)
  const [selected, select] = useState(-1)
  const [busy, setBusy] = useState(false)
  const [msg, notify] = useState('')
  const lock = useRef(false)
  const setPaused = (val: boolean) => {
    pause(val)
    localStorage.setItem('paused', String(val))
  }
  const exit = () => {
    play(false)
    setReview(null)
    setPast(undefined)
    select(-1)
  }
  const run = useCallback(async (op: string, params: object) => {
    if (lock.current) return
    lock.current = true
    setBusy(true)
    try {
      const t = await api(op, params).catch((e) => {
        if (e instanceof ApiError && e.code === 'STALE_REV') {
          notify(e.message)
          return api('resume', { id: (params as { id: string }).id })
        }
        throw e
      })
      if (op !== 'step') {
        exit()
        open(null)
        if (op !== 'resume') setPaused(false)
      }
      setLive(t)
      select(-1)
      if (t.outcome) open('result')
      remember(t)
    } catch (e) {
      if (op === 'step') setPaused(true)
      notify(e instanceof ApiError ? e.message : '未能连接本地服务，请检查服务后重试')
    } finally {
      lock.current = false
      setBusy(false)
    }
  }, [])
  useEffect(() => {
    const id = recent()[0]?.id
    if (id) run('resume', { id })
    else run('new', { config: defaults })
  }, [run])
  useEffect(() => {
    if (!msg || !live) return
    const id = setTimeout(() => notify(''), 4500)
    return () => clearTimeout(id)
  }, [msg, live])
  const wait = speeds[speed][1]
  useEffect(() => {
    if (!live || live.outcome || live.needs_input || paused || busy || modal || review) return
    const id = setTimeout(() => run('step', { id: live.game_id, rev: live.rev }), wait)
    return () => clearTimeout(id)
  }, [live, paused, busy, modal, review, wait, run])
  useEffect(() => {
    if (!live || !review) return
    let active = true
    const id = setTimeout(
      () =>
        api('review', { id: live.game_id, ...review })
          .then((snapshot) => {
            if (active) setPast(snapshot)
          })
          .catch((e) => {
            if (active) {
              exit()
              notify(e.message)
            }
          }),
      35,
    )
    return () => {
      active = false
      clearTimeout(id)
    }
  }, [live, review])
  useEffect(() => {
    if (!playing || !review || !live || !past || past.rev !== review.at || modal) return
    if (past.rev === live.rev) {
      play(false)
      return
    }
    const timer = setTimeout(() => {
      select(-1)
      setReview({ ...review, at: review.at + 1 })
    }, wait)
    return () => clearTimeout(timer)
  }, [playing, review, live, past, modal, wait])
  useEffect(() => {
    function keydown(e: KeyboardEvent) {
      if (modal || e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return
      if (e.key === 'Escape') {
        if (review) exit()
        else select(-1)
      }
      if (e.code === 'Space' && !live?.outcome && !review && !(e.target instanceof HTMLButtonElement)) {
        e.preventDefault()
        setPaused(!paused)
      }
    }
    window.addEventListener('keydown', keydown)
    return () => window.removeEventListener('keydown', keydown)
  }, [paused, review, modal, live])
  if (!live)
    return (
      <div className="loading">
        <Brand />
        {msg || '正在开桌…'}
        {msg && (
          <>
            <button className="gold" onClick={() => location.reload()}>
              重试
            </button>
            <button className="soft" onClick={() => run('new', { config: defaults })}>
              开启新对局
            </button>
          </>
        )}
      </div>
    )
  const t = past ?? live
  const jump = (at: number, full = review?.full ?? false) => {
    if (busy) return
    play(false)
    open(null)
    select(-1)
    setReview({ at, full })
  }
  const loading =
    !!review && (!past || past.rev !== review.at || (!past.outcome && !!past.hands !== review.full))
  const current = { id: live.game_id, rev: live.rev }
  const stepDisabled = busy || !!live.outcome || live.needs_input || !!review
  return (
    <div className="app">
      <header>
        <Brand />
        <div className="toolbar">
          <label className="speed" title="机器人行牌速度">
            <Gauge />
            <select
              value={speed}
              aria-label="行牌速度"
              onChange={(e) => {
                changeSpeed(+e.target.value)
                localStorage.setItem('speed', e.target.value)
              }}
            >
              {speeds.map(([name], i) => (
                <option value={i} key={name}>
                  {name}
                </option>
              ))}
            </select>
            <ChevronDown size={14} />
          </label>
          {review ? (
            <button
              disabled={loading && !playing}
              onClick={() => {
                if (!playing && t.rev === live.rev) jump(0)
                play(!playing)
              }}
            >
              {playing ? (
                <>
                  <Pause />
                  暂停复盘
                </>
              ) : (
                <>
                  <Play />
                  播放复盘
                </>
              )}
            </button>
          ) : (
            <button disabled={!!live.outcome} onClick={() => setPaused(!paused)}>
              {paused ? (
                <>
                  <Play />
                  继续
                </>
              ) : (
                <>
                  <Pause />
                  暂停
                </>
              )}
            </button>
          )}
          <button
            disabled={review ? loading || t.rev >= live.rev : stepDisabled}
            onClick={() => {
              if (review) jump(t.rev + 1)
              else {
                setPaused(true)
                run('step', current)
              }
            }}
            title="暂停并推进一个步骤"
          >
            <StepForward />
            单步
          </button>
        </div>
        <button className="files" onClick={() => open('files')} disabled={busy}>
          <FolderClock />
          牌谱
        </button>
        <button className="gold" onClick={() => open('new')} disabled={busy}>
          <Plus />
          新对局
        </button>
      </header>
      <main data-rev={t.rev}>
        <Board
          {...{ t, selected, select, paused, busy }}
          reviewing={!!review}
          result={() => open('result')}
          step={(action) => run('step', { ...current, action })}
        />
        <Sidebar
          showRules={() => open('rules')}
          showStandings={() => open('standings')}
          {...{ t, live, selected, jump, exit, loading }}
          full={!!review?.full}
          reviewing={!!review}
          at={review?.at ?? live.rev}
          branch={(at) => run('branch', { id: live.game_id, at })}
        />
      </main>
      {modal && (
        <Modal
          title={
            {
              rules: '本副规则',
              new: '新对局',
              files: '本地牌谱',
              standings: '一风赛 · 积分榜',
              result: live.competition?.finished ? '一风赛 · 最终排名' : '第 ' + live.session.round + ' 副结算',
            }[modal]
          }
          close={() => open(null)}
        >
          {modal === 'new' ? (
            <Setup {...{ t, run }} />
          ) : modal === 'standings' ? (
            <Standings t={t} />
          ) : modal === 'rules' ? (
            <RuleSettings t={t} rules={t.position.rules} />
          ) : modal === 'files' ? (
            <Archives t={live} list={recent()} {...{ run, notify }} />
          ) : (
            <Settlement t={live} {...{ run, notify }} setup={() => open('new')} review={() => jump(0)} />
          )}
          {msg && <p role="alert">{msg}</p>}
        </Modal>
      )}
      {msg && !modal && (
        <button className="toast" role="alert" onClick={() => notify('')}>
          {msg}
          <X size={15} />
        </button>
      )}
    </div>
  )
}
createRoot(document.getElementById('root')!).render(<App />)
