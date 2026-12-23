import { ArrowLeft, SlidersHorizontal, ChevronRight } from 'lucide-react'
import type { Table } from './model'

type Option = readonly [string | number | boolean, string]
type Field = readonly [string, string, string, string, readonly Option[]]
const ziMo = [
  [true, '另加自摸 1 番'],
  [false, '不另加自摸番'],
] as const
const groups = [
  [
    '和牌与计番',
    [
      [
        'E07',
        'dealer_continues',
        '庄家和牌连庄',
        '连庄时继续享有小和庄家 1 番，不累加。闲家和牌或荒庄后轮庄。',
        [
          [false, '每副轮庄'],
          [true, '庄家和牌连庄'],
        ],
      ],
      ['Q01', 'gang_shang_hua_zi_mo', '杠上花', '杠后补牌和牌时，是否另计自摸。', ziMo],
      ['Q02', 'hai_di_zi_mo', '海底', '海底和牌时，是否另计自摸。', ziMo],
      [
        'Q03',
        'qiang_gang_fan',
        '抢杠计番',
        '按点炮时仅加杠者加 1 番，可叠加全求人。按自摸时三家各加 1 番，不算全求人。两种都由加杠者承包。',
        [
          ['dian_pao', '按点炮计'],
          ['zi_mo', '按自摸计'],
        ],
      ],
      [
        'Q32',
        'quan_qiu_ren_da_hu',
        '全求人点炮',
        '四组明开单钓，暗杠不算。首个番种计 3 番，叠加其他番种时加 1 番。关闭后仍检查承包。',
        [
          [true, '计入大和'],
          [false, '不计番种'],
        ],
      ],
      [
        'Q13',
        'lai_allow_over_four',
        '癞子代牌上限',
        '只合计本人手牌与吃碰杠的牌。其他人的牌和牌河不占代牌名额。',
        [
          [false, '同种牌最多四张'],
          [true, '允许超过四张'],
        ],
      ],
      [
        'Q08',
        'guo_shui',
        '过水',
        '放过非金顶仍可接金顶。摸牌、补牌或吃碰生效后解除。',
        [
          ['all', '限制所有牌'],
          ['same_tile', '仅限制同牌'],
          ['off', '关闭'],
        ],
      ],
      [
        'Q12',
        'peng_peng_all_wait',
        '见字和',
        '碰碰和持癞全听，只可自摸或抢杠。不逐张核算 6 番。',
        [
          ['shape', '按牌型，含暗刻'],
          ['four_open', '须四组开口'],
          ['off', '关闭'],
        ],
      ],
    ],
  ],
  [
    '皮子与推金',
    [
      [
        'Q22',
        'pi_fan',
        '普通皮子杠',
        '红中仍计 1 番，癞子仍计 2 番。',
        [
          [1, '每张 1 番'],
          [0, '不计番'],
        ],
      ],
      [
        'Q24',
        'qi_pi_red',
        '七皮计数',
        '仅影响七皮，红中仍计入十杠。',
        [
          [true, '计入红中'],
          [false, '不计红中'],
        ],
      ],
      [
        'Q42',
        'tui_jin_dealer',
        '推金的公开番数',
        '金顶者须已开口。只算公开牌组、杠和所选庄家番。',
        [
          [true, '计庄家 1 番'],
          [false, '不计庄家番'],
        ],
      ],
      [
        'Q44',
        'tui_jin_liability',
        '推金留皮承包',
        '全桌每两家满 6 番才可停推。关闭后只提示推金，不记漏推或停和。',
        [
          ['any_retained', '留皮须复核'],
          ['end_with_pi_exempt', '打皮不补时本轮豁免'],
          ['off', '关闭留皮承包'],
        ],
      ],
      [
        'Q45',
        'tui_jin_repair',
        '漏推后补救',
        '允许补救时，补完手中皮子或全桌够番即可解除承包。停和单独判断。',
        [
          [true, '允许补救'],
          [false, '本副保留承包责任'],
        ],
      ],
      [
        'Q46',
        'tui_jin_stop_hu',
        '漏推者和牌资格',
        '选择停和后，本副不能自摸、接炮或抢杠，补推后也不恢复。',
        [
          [false, '仍可和牌'],
          [true, '本副停和'],
        ],
      ],
    ],
  ],
  [
    '承包与下雨',
    [
      [
        'Q37',
        'xia_yu_tiles',
        '下雨的有效牌',
        '须同花色。特殊牌仅在打出不补时计入。',
        [
          ['ordinary', '仅普通牌'],
          ['include_pi', '普通牌和皮子'],
          ['include_lai', '普通牌和癞子'],
          ['all_suited', '普通牌、皮子和癞子'],
        ],
      ],
      [
        'Q38',
        'xia_yu_duration',
        '下雨的时限',
        '逐家检查。第四组开口出现异色时，解除对该家的下雨义务。',
        [
          ['every_turn', '每轮，不可补救'],
          ['next_turn', '仅下一轮'],
          ['first_chance', '仅首次有牌时'],
          ['every_turn_repair', '每轮，允许补救'],
        ],
      ],
    ],
  ],
  [
    '倍数与途中结算',
    [
      [
        'Q53',
        'closed_by_openings_only',
        '未开口与三阳',
        '决定暗杠或单张杠能否免去未开口罚分。',
        [
          [false, '未开口且未开杠'],
          [true, '只看未开口'],
        ],
      ],
      [
        'Q55',
        'stack_multipliers',
        '倍数叠加',
        '未开口或三阳遇到翻倍时的合并方式。',
        [
          [true, '相乘'],
          [false, '只取较高倍数'],
        ],
      ],
      [
        'Q56',
        'interim_multiplier',
        '七皮、十杠的途中金顶',
        '每人每副最多结算一次，不同玩家可分别达成。每家以 100 分为基数。',
        [
          ['none', '固定 100 分'],
          ['lai', '只计癞子翻倍'],
          ['lai_and_closed', '癞子和未开口倍数'],
        ],
      ],
    ],
  ],
] as const satisfies readonly (readonly [string, readonly Field[]])[]

type RuleField = (typeof groups)[number][1][number]
export type Rules = { [F in RuleField as F[1]]: F[4][number][0] }

// 从旧牌谱另开新局时只继承仍有效的选项。
export function newRules(t: Table): Rules {
  const keys = Object.keys(t.default_rules) as (keyof Rules)[]
  return Object.fromEntries(keys.map(k => [k, t.position.rules[k] ?? t.default_rules[k]])) as Rules
}

export function changes(t: Table, rules: Rules = t.position.rules) {
  return groups.reduce(
    (n, [, fields]) => n + fields.filter(([, key]) => key in rules && rules[key] !== t.default_rules[key]).length,
    0,
  )
}

export function RuleButton({ t, rules, edit }: { t: Table; rules: Rules; edit: () => void }) {
  const count = changes(t, rules)
  return (
    <button type="button" className="rule-button" aria-label="规则设置" onClick={edit}>
      <SlidersHorizontal size={17} /> 规则设置 <span>{count ? '已改 ' + count + ' 项' : '默认规则'}</span>
      <ChevronRight size={16} />
    </button>
  )
}

type Props = { t: Table; rules: Rules; onChange?: (rules: Rules) => void; done?: () => void }
export function RuleSettings({ t, rules, onChange, done }: Props) {
  const count = changes(t, rules)
  const version = onChange ? 6 : (t.position.replay_version ?? 6)
  const legacy = version < 5
  const oldMode = (rules as Rules & { quan_qiu_ren_exemption?: string }).quan_qiu_ren_exemption
  return (
    <div className="rule-settings">
      <div className="row">
        <strong>
          {count ? '已改 ' + count + ' 项' : '默认规则'} · 共 {Object.keys(rules).length} 项
        </strong>
        {onChange && (
          <button type="button" className="link" disabled={!count} onClick={() => onChange(t.default_rules)}>
            恢复默认
          </button>
        )}
      </div>
      <p>
        {legacy
          ? '旧谱沿用原规则。抢杠按' + (t.position.replay_version === 1 ? '自摸' : '点炮') +
            '计番。全求人只查承包，按' + (oldMode?.startsWith('include') ? '含点炮张的手牌' : '剩余手牌') +
            '检查全将，' + (oldMode?.endsWith('allow_pi') ? '认可' : '不认可') + '二五八皮子。'
          : '全求人仅在打出或按点炮计的加杠牌为二五八时检查承包。出牌或加杠前手里全是普通二五八可豁免全求人，抢杠承包仍有效。'}
      </p>
      {version >= 6 && (
        <p>清一色第四口仍同色，须下雨的人打出同色二五八让该家和牌，免全求人承包。第三口供牌人仍承包，抢杠和此前的漏打另算。</p>
      )}
      <div className="rule-list">
        {groups.map(([title, fields]) => (
          <section key={title}>
            <h3>{title}</h3>
            {fields.map(([id, key, label, hint, options]) => {
              if (!(key in rules)) return null
              const current = rules[key]
              const modified = current !== t.default_rules[key]
              return (
                <div className="rule-row" key={key} data-modified={modified}>
                  <div>
                    <span>{id}</span>
                    {label}
                    <small>{hint}</small>
                  </div>
                  {onChange ? (
                    <select
                      aria-label={label}
                      data-rule={key}
                      value={String(current)}
                      onChange={(e) => {
                        const selected = options.find(([v]) => String(v) === e.currentTarget.value)
                        if (selected) onChange({ ...rules, [key]: selected[0] })
                      }}
                    >
                      {options.map(([v, name]) => (
                        <option key={String(v)} value={String(v)}>
                          {name}
                          {v === t.default_rules[key] ? '（默认）' : ''}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <strong data-rule={key}>{options.find(([v]) => current === v)?.[1]}</strong>
                  )}
                </div>
              )
            })}
          </section>
        ))}
      </div>
      <div className="row rule-footer">
        <small>
          {onChange ? '开局后规则锁定，每副牌谱均保存完整设置。' : '本副规则已锁定，复盘和分支沿用此设置。'}
        </small>
        {done && (
          <button type="button" className="gold" onClick={done}>
            <ArrowLeft size={16} />
            返回开局
          </button>
        )}
      </div>
    </div>
  )
}
