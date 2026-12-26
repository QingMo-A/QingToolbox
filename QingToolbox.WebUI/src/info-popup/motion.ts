/**
 * CSS `linear()` easing sampled from a damped spring that has settled by the
 * end of the transition. `overshoot` is the fraction the value travels past
 * its target before it comes back (0.02 = 2%).
 */
export function springEasing(overshoot: number, samples = 48): string {
  const decay = 8 // Envelope e^-8 ≈ 0.0003 at t = 1: settled.
  const frequency = (decay * Math.PI) / -Math.log(Math.max(1e-4, overshoot))
  const points: string[] = []
  for (let index = 0; index <= samples; index++) {
    const t = index / samples
    const value = index === samples
      ? 1
      : 1 - Math.exp(-decay * t) * (Math.cos(frequency * t) + (decay / frequency) * Math.sin(frequency * t))
    points.push(String(Math.round(value * 10_000) / 10_000))
  }
  return `linear(${points.join(', ')})`
}

/** Cards arriving from the screen edge settle with a small, visible give. */
export const ARRIVE = springEasing(0.025)
/** Cards making room for each other glide without a noticeable bounce. */
export const GLIDE = springEasing(0.006)
/** Leaving accelerates away, the reverse of arriving. */
export const DEPART = 'cubic-bezier(.5, 0, .75, .15)'
/** After a flick the card already has speed, so it only decelerates. */
export const FLING = 'cubic-bezier(.15, .55, .3, 1)'
