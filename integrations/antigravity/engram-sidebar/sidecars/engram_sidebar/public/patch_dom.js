(() => {
  /**
   * Keyed section patcher: updates only sections whose HTML string changed,
   * preserving focus, scroll position, and unchanged DOM subtrees.
   */
  function focusSelectorFor(el) {
    if (!el || typeof el.getAttribute !== 'function') return '';
    if (el.id) return `#${el.id}`;
    for (const attr of ['data-tab', 'data-win', 'data-act', 'data-tool']) {
      const val = el.getAttribute(attr);
      if (val) return `[${attr}="${val.replaceAll('"', '\\"')}"]`;
    }
    return '';
  }

  function patchSections(root, sections) {
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    const focusSel = active && root.contains?.(active) ? focusSelectorFor(active) : '';
    let swapped = false;

    const existing = new Map();
    for (const child of Array.from(root.children)) {
      const k = child.getAttribute?.('data-key');
      if (k) existing.set(k, child);
    }

    const wantedKeys = new Set(sections.map((s) => s.key));
    for (const [k, el] of existing) {
      if (!wantedKeys.has(k)) el.remove();
    }

    let cursor = root.firstElementChild;
    for (const { key, html } of sections) {
      let el = existing.get(key);
      if (!el) {
        el = document.createElement('div');
        el.setAttribute('data-key', key);
        el.className = 'patch-slot';
        el.dataset.html = html;
        el.innerHTML = html;
        root.insertBefore(el, cursor);
      } else {
        if (el.dataset.html !== html) {
          el.dataset.html = html;
          el.innerHTML = html;
          swapped = true;
        }
        if (el !== cursor) {
          root.insertBefore(el, cursor);
        } else {
          cursor = cursor.nextElementSibling;
        }
      }
      if (el.nextElementSibling !== cursor && cursor !== el.nextElementSibling) {
        cursor = el.nextElementSibling;
      }
    }

    // Remove any initial unkeyed placeholder nodes once keyed slots exist.
    for (const child of Array.from(root.children)) {
      if (!child.getAttribute?.('data-key')) child.remove();
    }

    if (swapped && focusSel && typeof root.querySelector === 'function') {
      const stillFocused = typeof document !== 'undefined' ? document.activeElement : null;
      if (!stillFocused || !root.contains?.(stillFocused)) {
        const nextFocus = root.querySelector(focusSel);
        nextFocus?.focus?.();
      }
    }
  }

  window.patchSections = patchSections;
})();
