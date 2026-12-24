import test from 'node:test'
import assert from 'node:assert/strict'
import { chromium } from 'playwright'

const url = process.env.MAHJONG_M13_URL
test('M13-A 牌桌开局、行牌、恢复和分支', { skip: !url, timeout: 90000 }, async (ctx) => {
  const browser = await chromium.launch({ channel: 'chrome', headless: true })
  ctx.after(() => browser.close())
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  page.setDefaultTimeout(8000)
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  page.on('response', r => { if (r.status() >= 400) errors.push(r.url()) })
  const click = name => page.getByRole('button', { name, exact: true }).click()
  const ready = rev => page.locator('main[data-rev="' + rev + '"]').waitFor()
  await page.goto(url)
  await ready(0)
  assert.equal(await page.locator('.info .policy').textContent(), 'M13-A')
  await click('新对局')
  assert.match(await page.locator('dialog').innerText(), /M13-A/)
  assert.doesNotMatch(await page.locator('dialog').innerText(), /机器人策略|分座设置|感知与记忆|模拟组数/)
  await page.fill('#seed', '42')
  await click('开始对局')
  await page.locator('dialog').waitFor({ state: 'hidden' })
  await click('暂停')
  const first = page.locator('button[data-tile="4w"]').first()
  await first.click()
  await first.click()
  await ready(1)
  await page.reload()
  await ready(1)
  await click('单步')
  await ready(2)
  await click('算牌辅助')
  await page.locator('.counts').first().waitFor()
  assert.equal(await page.locator('.advice-level').count(), 0)
  assert.deepEqual(errors, [])

  const api = async (op, args) => {
    const r = await fetch(url + '/api', { method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ op, ...args }) })
    const data = await r.json()
    assert.equal(r.status, 200, JSON.stringify(data.message))
    return data
  }
  const deal = async start => {
    let t = start
    while (!t.outcome) {
      assert.ok(t.rev < 1024)
      assert.equal(t.m13_mode, true)
      assert.equal(t.m13_changes, undefined)
      assert.equal(t.hands, undefined)
      const action = t.needs_input ? ['hu','pass','discard','dan_gang']
        .map(k => t.legal_actions.find(a => a.type === k)).find(Boolean) : undefined
      t = await api('step', { id: t.game_id, rev: t.rev, action })
    }
    const archive = await api('export', { id: t.game_id })
    return { t, archive }
  }
  let verified = false
  for (const seed of ['42','86','37','128','101','332','57','9']) {
    const start = await api('new', { config: { seed, human:'C', dealer:'A', policy:'basic', match_mode:'one_wind' } })
    assert.deepEqual(Object.values(start.session.players).map(p=>p.type), ['m13a','m13a','human','m13a'])
    const {t,archive} = await deal(start)
    assert.equal(archive.m13_changes[2], null)
    const marker = archive.m13_changes.find(m => m && m < t.rev)
    if (!marker) continue
    for (const at of [marker - 1, marker]) {
      const branch = await api('branch', { id: t.game_id, at })
      await api('resume', { id: t.game_id })
      const restored = await api('resume', { id: branch.game_id })
      const copy = await deal(restored)
      assert.deepEqual(copy.archive.m13_changes, archive.m13_changes)
      assert.deepEqual(copy.archive.record.steps, archive.record.steps)
      assert.deepEqual(copy.t.outcome, t.outcome)
    }
    const next = await api('next', { id:t.game_id, rev:t.rev })
    assert.equal(next.rev, 0)
    assert.equal(next.session.round, 2)
    assert.deepEqual(next.session.players, start.session.players)
    console.log('M13-A verified', seed, t.rev, archive.m13_changes)
    verified = true
    break
  }
  assert.ok(verified, '应覆盖一次真实改打')
})
