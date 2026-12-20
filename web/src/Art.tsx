import { memo } from 'react'
import { tileName } from './model'

const red = '#be302c',
  navy = '#14294f',
  green = '#08764f'
const ink = [navy, green, red]
const patterns = [
  [],
  [4],
  [1, 7],
  [0, 4, 8],
  [0, 2, 6, 8],
  [0, 2, 4, 6, 8],
  [0, 2, 3, 5, 6, 8],
  [0, 1, 2, 3, 5, 6, 8],
  [0, 2, 3, 5, 6, 8, 9, 10],
  [0, 1, 2, 3, 4, 5, 6, 7, 8],
]
const dotInk = ['', '0', '01', '102', '0110', '10201', '111111', '2221111', '00000000', '000222111']
function Dot({ x, y, r, c }: { x: number; y: number; r: number; c: string }) {
  return (
    <g transform={`translate(${x} ${y}) scale(${r / 10})`} fill={c}>
      <circle r="10" />
      <circle r="6.7" fill="none" stroke="#fff8d9" strokeWidth="1.2" />
      <circle r="3.3" fill="#fff8d9" />
      <circle r="2.1" />
    </g>
  )
}
function Dots({ n }: { n: number }) {
  if (n === 1)
    return (
      <g transform="translate(30 41)">
        <circle r="26" fill={green} />
        <circle r="23" strokeWidth="1.3" stroke="#fff8d9" fill={navy} />
        {Array.from({ length: 12 }, (_, i) => (
          <path
            key={i}
            transform={`rotate(${30 * i})`}
            d="M0-10Q-9-20 0-21Q9-20 0-10Z"
            stroke="#fff5ce"
            fill={green}
            strokeWidth="1.2"
          />
        ))}
        <Dot x={0} y={0} r={11} c={red} />
      </g>
    )
  return (
    <>
      {patterns[n].map((loc, i) => {
        let x = 30 + ((loc % 3) - 1) * (n === 9 ? 17 : 13),
          y = 41 + (Math.floor(loc / 3) - 1) * 25
        if (n === 2) y = i ? 57 : 25
        if (n === 4) y = i < 2 ? 26 : 56
        if (n === 7 && i < 3) {
          x = 12 + 18 * i
          y = 10 + i * 8
        }
        if (n === 8) {
          x = 17 + (i % 2) * 26
          y = 12.5 + 19 * Math.floor(i / 2)
        }
        return (
          <Dot
            key={i}
            x={x}
            y={y}
            r={n === 2 ? 14 : n === 9 ? 8 : n >= 7 ? 8.8 : 11.3}
            c={ink[+dotInk[n][i]]}
          />
        )
      })}
    </>
  )
}
function Bird() {
  return (
    <g>
      <path
        fill={green}
        d="M6 21Q18 20 24 10Q33 2 41 14L35 30Q54 34 46 52L54 75L36 62L33 78L23 56Q6 48 18 29L25 20Z"
      />
      <path fill={navy} d="M4 22L21 16L26 21ZM25 32Q10 54 38 65L29 46ZM38 32L52 40L53 55Z" />
      <path fill={red} d="M25 12Q22 5 15 3Q29 0 33 9L40 3L39 11ZM21 29Q25 25 32 25L26 35L17 40L18 34Z" />
      <path d="M28 31Q27 44 48 61Q41 38 28 31Z" stroke="#fff6db" strokeWidth="2" fill={green} />
      <circle cx="30" cy="16" r="4.8" fill="#fff6db" />
      <circle cx="29" cy="16" r="2.6" fill={navy} />
      <path d="M24 57L20 68M12 68H26" stroke={red} strokeWidth="3.5" strokeLinecap="round" />
    </g>
  )
}
function Bamboo({ n }: { n: number }) {
  if (n === 1) return <Bird />
  const rows = [[0], [1], [1, 1], [1, 2], [2, 2], [2, 1, 2], [3, 3], [1, 3, 3], [4, 4], [3, 3, 3]][n]
  return (
    <>
      {rows.map((count, j) =>
        Array.from({ length: count }, (_, i) => {
          const x = 30 + (i - (count - 1) / 2) * (count === 4 ? 13 : count === 3 ? 17 : 23)
          const y = 41 + (j - (rows.length - 1) / 2) * (rows.length === 3 ? 24 : 35)
          const color =
            (count === 1 && n !== 2) || (n === 9 && i === 1)
              ? red
              : (n === 8 && i % 3 !== 0) || (n === 6 && j === 1)
                ? navy
                : green
          const angle = n === 8 ? (i % 2 === 0 ? -14 : 14) * (j === 0 ? 1 : -1) : 0
          return (
            <g
              key={j * 5 + i}
              transform={`translate(${x} ${y}) rotate(${angle}) scale(${count === 4 ? 0.76 : 1} ${rows.length === 3 ? 0.72 : 1})`}
              fill={color}
            >
              <rect x="-4" y="-13" width="8" height="26" rx="3" />
              {[-12, 0, 12].map((v) => (
                <rect key={v} x="-6" y={v - 2.2} width="12" height="4.4" rx="2" />
              ))}
              <path d="M-1-10V-3 M-1 3V10" stroke="#fff8de" strokeWidth="1.6" />
            </g>
          )
        }),
      )}
    </>
  )
}
function Face({ code }: { code: string }) {
  const n = +code[0],
    suit = code[1]
  if (suit === 't') return <Bamboo n={n} />
  if (suit === 'b') return <Dots n={n} />
  if (suit === 'w')
    return (
      <g textAnchor="middle" fontWeight="900">
        <text x="30" y="34" fontSize="37" fill={navy}>
          {'一二三四五六七八九'[n - 1]}
        </text>
        <text x="30" y="75" fontSize="44" fill={red}>
          萬
        </text>
      </g>
    )
  if (n === 7)
    return (
      <g fill="none" stroke={navy}>
        <rect x="10" y="11" width="40" height="60" rx="3" strokeWidth="5" />
        <rect x="15" y="16" width="30" height="50" strokeWidth="1.5" />
      </g>
    )
  return (
    <text
      x="30"
      y="61"
      textAnchor="middle"
      fontSize="54"
      fill={n === 5 ? red : n === 6 ? green : navy}
      fontWeight="900"
    >
      {'東南西北中發'[n - 1]}
    </text>
  )
}
export const Tile = memo(function Tile({
  code,
  tag,
  extra = '',
}: {
  code?: string
  tag?: string
  extra?: string
}) {
  return (
    <span
      className={`tile ${code ? 'face' : 'back'} ${extra}`}
      title={code ? tileName(code) : undefined}
      role="img"
      aria-label={code ? tileName(code) : '牌背'}
    >
      {code ? (
        <svg viewBox="0 0 60 82" aria-hidden="true">
          <Face code={code} />
        </svg>
      ) : (
        <i />
      )}
      {tag && <small className={tag === '癞' ? 'lai' : ''}>{tag}</small>}
    </span>
  )
})
export function Mascot({ idx }: { idx: number }) {
  const panda = idx === 2,
    owl = idx === 3,
    fox = idx === 1
  const accent = ['#efb95c', '#df753e', '#f6ebdb', '#829fb3'][idx]
  const shade = ['#794936', '#a34324', '#28313c', '#32485f'][idx]
  const white = '#fff0d3',
    eye = '#23202a'
  return (
    <svg className="avatar" viewBox="0 0 100 100" aria-hidden="true">
      <rect width="100" height="100" fill={['#ad493b', '#456457', '#b17844', '#3a5963'][idx]} />
      <path d="M0 80L100 49V100H0Z" opacity=".18" />
      {[0, 1].map((i) => (
        <g key={i} transform={i ? 'translate(100 0) scale(-1 1)' : ''}>
          {panda ? (
            <circle cx="21" cy="30" r="17" fill={shade} />
          ) : (
            <>
              <path fill={accent} d="M12 49Q6 32 15 9Q30 13 42 28Z" />
              <path fill={shade} d="M17 38L19 19L34 30Z" />
            </>
          )}
        </g>
      ))}
      <ellipse cx="50" cy="100" rx="34" ry="28" fill={shade} />
      <path
        fill={accent}
        d={fox ? 'M8 64L24 37Q49 5 76 37L92 64L50 88Z' : 'M10 61Q13 23 50 22Q87 23 90 61C94 94 6 94 10 61'}
      />
      {owl ? (
        <path d="M12 37Q37 39 50 51Q66 39 88 37Q93 81 50 84Q7 81 12 37" fill={white} />
      ) : (
        <path d="M10 60Q35 56 50 70Q67 56 90 60Q85 77 50 86Q15 77 10 60" fill={white} />
      )}
      {idx === 0 && (
        <path
          d="M36 25L41 39L44 23M50 22V41M56 23L60 38L64 25M11 52L24 57L11 59M89 52L76 57L89 59"
          stroke={shade}
          strokeWidth="3.5"
          fill={shade}
        />
      )}
      {[32, 68].map((x) => (
        <g key={x}>
          {panda && (
            <ellipse
              cx={x}
              cy="55"
              rx="13"
              ry="17"
              transform={`rotate(${x === 32 ? 36 : -36} ${x} 55)`}
              fill={shade}
            />
          )}
          {owl && <circle cx={x} cy="55" r="15" stroke={shade} fill="#f0bb52" strokeWidth="4" />}
          <ellipse cx={x} cy="54" rx={owl ? 8 : 5.2} ry={owl ? 9 : 7} fill={eye} />
          <circle cx={x - 1.5} cy="51" r="2" fill="white" />
          {!panda && !owl && <ellipse cx={x} cy="67" rx="6" ry="3" fill="#e99271" />}
        </g>
      ))}
      {owl ? (
        <path d="M42 64L50 77L58 64L50 60Z" fill="#ce7731" />
      ) : (
        <>
          <path d="M43 64Q50 61 57 64Q56 70 50 70Q44 69 43 64" fill={eye} />
          <path d="M42 73Q46 77 50 70Q54 77 58 73" fill="none" stroke={eye} strokeWidth="2" />
        </>
      )}
      <path
        d="M22 79L51 86L78 79L68 91L43 95L24 89Z"
        fill={['#245f59', '#9a242e', '#276056', '#b44e38'][idx]}
      />
      <circle cx="52" cy="90" r="4" fill="#eac673" />
    </svg>
  )
}
export function Brand() {
  return (
    <div className="brand">
      <svg width="38" height="40" viewBox="0 0 40 42" aria-hidden="true">
        <g stroke="currentColor" strokeWidth="2.2" fill="none">
          <rect width="23" height="31" x="4" y="6" rx="4" transform="rotate(-11 15 21)" />
          <rect width="23" height="32" x="13" y="5" rx="4" transform="rotate(9 25 21)" fill="#172323" />
        </g>
        <g transform="rotate(9 25 21)" fill="currentColor">
          <path d="M23 11H27V31H23Z M17 15H33V25H17Z" />
          <path fill="#172323" d="M20 18H23V22H20Z M27 18H30V22H27Z" />
        </g>
      </svg>
      <h1>武汉麻将</h1>
      <span>口口番</span>
    </div>
  )
}
