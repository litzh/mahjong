import test from 'node:test'
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { once } from 'node:events'
import { chromium } from 'playwright'

test('真人对战、恢复、结算、复盘与分支', { timeout: 90000 }, async (ctx) => {
  const dir = await mkdtemp(join(tmpdir(), 'mahjong-'))
  const service = spawn('../target/debug/mahjong-web', [], {
    env: { ...process.env, MAHJONG_PORT: '0', MAHJONG_DATA: dir },
    stdio: ['ignore', 'pipe', 'inherit'],
  })
  ctx.after(async () => {
    service.kill()
    await rm(dir, { recursive: true, force: true })
  })
  const [output] = await once(service.stdout, 'data')
  const url = output.toString().match(/http:\/\/127\.0\.0\.1:\d+/)[0]
  const browser = await chromium.launch({ channel: 'chrome', headless: true })
  ctx.after(() => browser.close())
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  page.setDefaultTimeout(4000)
  const errors = []
  page.on('pageerror', (e) => {
    console.error(e)
    errors.push(e.message)
  })
  page.on('response', (r) => {
    if (r.status() >= 400) errors.push(r.status() + ' ' + r.url())
  })
  const capture = async (name) => {
    if (process.env.TABLE_SHOTS) await page.screenshot({ path: join(process.env.TABLE_SHOTS, name + '.png') })
  }
  const button = (name) => page.getByRole('button', { name, exact: true })
  const click = (name) => button(name).click()
  const loc = (s) => page.locator(s)
  const waitStep = (n) => loc('main[data-rev="' + n + '"]').waitFor()
  const newRound = async (seed, policy, seat = '东') => {
    await click('新对局')
    await capture('modal')
    await page.fill('#seed', seed)
    await loc('.segments').first().getByText(seat).click()
    await loc('.segments').last().getByText(seat).click()
    if (policy) await page.locator('.policies button', { hasText: policy }).click()
    await click('开始对局')
    await waitStep(0)
    await page.locator('dialog').waitFor({ state: 'hidden' })
  }
  await page.goto(url)
  await waitStep(0)
  await newRound('42', '完全随机')
  await click('暂停')
  for (const option of ['打出不补', '杠并补牌']) {
    assert.deepEqual(await loc('.mapping .tile').evaluateAll((tiles) => tiles.map((tile) => tile.title)), [
      '白板',
      '红中',
      '发财',
      '白板',
      '东风',
    ])
    const green = loc('button[data-tile="6z"]').first()
    assert.equal(await green.locator('small').textContent(), '皮')
    await green.click()
    await waitStep(0)
    await capture('choice')
    await click(option)
    await waitStep(1)
    assert.equal(await loc('.compass strong').textContent(), '81')
    assert.equal(await loc('.singles.self .face').count(), 1)
    assert.equal(await loc('.rack.self button').count(), option === '打出不补' ? 13 : 14)
    if (option === '打出不补') {
      await click('同种重开')
      await waitStep(0)
      await click('暂停')
    }
  }
  await newRound('42', '基础随机')
  assert.equal(await loc('.rack.self button').count(), 14)
  assert.equal(await loc('.rack.across .back').count(), 13)
  await capture('dealt')
  await click('算牌辅助')
  await loc('.counts').first().waitFor()
  assert.equal(await loc('.counts .tile').count(), 34)
  await click('牌局记录')
  await click('暂停')
  const first = loc('button[data-tile="4w"]').first()
  await first.click()
  await first.click()
  await waitStep(1)
  await page.reload()
  await waitStep(1)
  assert.equal(await loc('.mapping .face').count(), 5)
  await click('单步')
  await waitStep(2)
  await click('算牌辅助')
  await loc('.counts').first().waitFor()
  await capture('study')
  assert.equal(await loc('.counts .tile').count(), 34)
  await click('牌局记录')
  await page.selectOption('select', '3')
  await click('继续')
  const seen = new Set()
  for (let n = 0; n < 100; n++) {
    await page.waitForFunction(() =>
      document.querySelector('dialog,.rack.self button:enabled,.controls button:enabled'),
    )
    if (await loc('dialog').count()) break
    const rev = await loc('main').getAttribute('data-rev')
    if (+rev >= 48 && !seen.has('mid')) {
      seen.add('mid')
      await capture('mid')
      await page.setViewportSize({ width: 1280, height: 720 })
      await capture('small')
    }
    const action = loc('.controls button:enabled')
    if (await action.count()) {
      const hu = loc('[data-action=hu]'),
        pass = loc('[data-action=pass]')
      await ((await hu.count()) ? hu : (await pass.count()) ? pass : action.last()).click()
    } else {
      const tile = loc('.rack.self button:enabled').first()
      await tile.click()
      const act = loc('.controls button:enabled')
      await act.last().click()
    }
    await page.waitForFunction((r) => document.querySelector('main').dataset.rev !== r, rev)
  }
  await button('导出').waitFor()
  await page.getByRole('dialog').getByTitle('关闭').click()
  await capture('finish')
  await click('查看结算')
  await capture('ended')
  const downloading = page.waitForEvent('download')
  await click('导出')
  const record = await downloading
  await page.getByRole('dialog').getByText('复盘').click()
  await waitStep(0)
  assert.equal(await loc('.mapping .face').count(), 5)
  await page.getByLabel('全知视角').check()
  await loc('.rack.right .face').first().waitFor()
  await capture('review')
  await page.selectOption('select', '2')
  await click('播放复盘')
  await waitStep(1)
  await click('暂停复盘')
  await loc('input[type=range]').press('Home')
  await waitStep(0)
  await click('从这里改打')
  await page.selectOption('select', '3')
  await loc('.review').waitFor({ state: 'hidden' })
  assert.equal(await loc('.rack.right .face').count(), 0)
  await click('牌谱')
  await loc('input[type=file]').setInputFiles(await record.path())
  await button('导出').waitFor()
  await page.locator('.settlement button.gold').click()
  await page.getByRole('heading', { name: '第 2 副' }).waitFor()
  await page.waitForFunction(() =>
    document.querySelector('.rack.self button:enabled,.controls button:enabled'),
  )
  await capture('next')
  await newRound('101', '完全随机', '北')
  assert.equal(await loc('.seat.self b').textContent(), '北')
  assert.equal(await loc('.seat.right b').textContent(), '东')
  assert.equal(await loc('.policy').textContent(), '完全随机')
  const play = async (moves) => {
    for (const move of moves.split(' ')) {
      await page.waitForFunction(() =>
        document.querySelector('.rack.self button:enabled,.controls button:enabled'),
      )
      const rev = await loc('main').getAttribute('data-rev')
      if (['hu', 'chi', 'peng', 'pass'].includes(move)) {
        if (move === 'chi') await capture('chi')
        await loc('[data-action=' + move + ']')
          .first()
          .click()
      } else {
        await loc('button[data-tile="' + move + '"]')
          .first()
          .click()
        await loc('[data-action=discard], [data-action=dan_gang]').last().click()
      }
      await page.waitForFunction((r) => document.querySelector('main').dataset.rev !== r, rev)
    }
  }
  await page.setViewportSize({ width: 1024, height: 720 })
  await newRound('34', '基础随机')
  await play('3z 7w 1b 4b 5b 6b 7b 8b 6b 1b 1t chi 2t 3t peng 4t peng 6t chi')
  await loc('button[data-tile="6z"]').first().click()
  await click('打出不补')
  await waitStep(118)
  await loc('[data-action=hu]').waitFor()
  await click('暂停')
  await play('pass')
  await waitStep(119)
  await loc('.controls').getByText('已过水 · 暂不能和点炮').waitFor()
  await capture('guo-shui')
  await page.reload()
  await waitStep(119)
  await loc('.controls').getByText('已过水 · 暂不能和点炮').waitFor()
  await newRound('175', '基础随机')
  await play('6b 7b 5z 5z 1w 5w peng 5w 9w 5b 8w 6t 6w peng 6t 8t 2w 9t 3z 5z 1t 3b 4z 3z pass peng')
  await click('暂停')
  await play('4z')
  await waitStep(140)
  await loc('.controls').getByText('见字和 · 仅自摸或抢杠').waitFor()
  await capture('all-wait')
  await newRound('6', '基础随机')
  await play('2w 3w chi 3w chi 3w 6w 7w 6b 8w 1b 4z 8b 9b 3t chi 4t 3b 1w 2t 9b 4z hu')
  await page.getByRole('heading', { name: '东家和牌 · 杠上花' }).waitFor()
  await capture('hu')
  await page.getByRole('dialog').getByTitle('关闭').click()
  await click('新对局')
  await page.fill('#seed', '42')
  await click('规则设置')
  const controls = loc('select[data-rule]')
  assert.equal(await controls.count(), 14)
  for (const control of await controls.all()) {
    assert.match(await control.locator('option:checked').innerText(), /默认/)
    await control.selectOption({ index: 1 })
  }
  await controls.first().scrollIntoViewIfNeeded()
  await capture('rules')
  await click('返回开局')
  assert.match(await button('规则设置').innerText(), /已改 14 项/)
  assert.equal(await loc('#seed').inputValue(), '42')
  await click('开始对局')
  await waitStep(0)
  await page.reload()
  await waitStep(0)
  await click('本副规则')
  assert.equal(await loc('dialog [data-modified=true] strong').count(), 14)
  assert.equal(await controls.count(), 0)
  await capture('current-rules')
  await page.getByRole('dialog').getByTitle('关闭').click()
  await click('新对局')
  await click('规则设置')
  await click('恢复默认')
  assert.equal(await loc('dialog [data-modified=true]').count(), 0)
  await click('返回开局')
  await page.getByRole('dialog').getByTitle('关闭').click()
  await click('本副规则')
  assert.equal(await loc('dialog [data-modified=true]').count(), 14)
  assert.deepEqual(errors, [])
})
