(() => {
  /**
   * Keyed section patcher: updates only sections whose HTML string changed,
   * preserving focus, scroll position, and unchanged DOM subtrees.
   */
  function patchSections(root, sections) {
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
  }

  window.patchSections = patchSections;
})();
