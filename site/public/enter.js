// Runs before anything is drawn: the door at the entrance, once per visit. src/enter.ts opens it. If that never
// happens, it gives way by itself.
try {
  if (!sessionStorage.getItem("entered") && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
    sessionStorage.setItem("entered", "yes");
    document.documentElement.classList.add("entering");
    setTimeout(() => document.documentElement.classList.remove("entering"), 5000);
  }
} catch {}
