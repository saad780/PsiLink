const controls = document.querySelector('.landscapes')
const toggle = controls.querySelector('.rotation')
const choices = Array.from(controls.querySelectorAll('input'))
const maps = document.querySelectorAll('.terrain img')
const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)')
let paused
let timer

function advance() {
  if (controls.querySelector('input:focus-visible')) return

  const current = choices.findIndex(choice => choice.checked)
  for (let step = 1; step < choices.length; step++) {
    const next = (current + step) % choices.length
    if (maps[next].complete && maps[next].naturalWidth) {
      choices[next].checked = true
      return
    }
  }
}

function schedule() {
  clearInterval(timer)
  if (!paused && !document.hidden) timer = setInterval(advance, 5000)
}

function setPaused(value) {
  paused = value
  toggle.classList.toggle('paused', paused)
  toggle.title = paused ? 'Play map slideshow' : 'Pause map slideshow'
  toggle.setAttribute('aria-label', toggle.title)
  schedule()
}

toggle.addEventListener('click', () => setPaused(!paused))
for (const choice of choices) choice.addEventListener('click', schedule)
document.addEventListener('visibilitychange', schedule)
reducedMotion.addEventListener('change', () => setPaused(reducedMotion.matches))
setPaused(reducedMotion.matches)
toggle.hidden = false
