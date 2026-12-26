// The background Worker behind "puedes salirte": once a minute it goes on with the Google Drive imports still running,
// asking the site's API for their steps (functions/api, `driveStep`), each its own request with its own CPU time.
// On the free plan one run may make 50 requests, so a big folder takes some minutes.
const SITE = "https://ycstudio.pages.dev";
const STEPS = 45;
const HANDS = 5;
const RUN_MS = 50_000; // done before the next run starts

export default {
  async scheduled(event, env) {
    const { results } = await env.DB.prepare("SELECT id, token FROM drive_imports WHERE state = 'running' ORDER BY created").all();
    const queue = [...results];
    const until = Date.now() + RUN_MS;
    let left = STEPS;
    const hand = async () => {
      while (left > 0 && queue.length && Date.now() < until) {
        left--;
        // In turns, so one big folder does not hold up another user's.
        const job = queue.shift();
        queue.push(job);
        const drop = () => queue.includes(job) && queue.splice(queue.indexOf(job), 1);
        try {
          const res = await fetch(`${SITE}/api/drive-imports/${job.id}/step`, {
            method: "POST",
            headers: { "x-import-token": job.token },
            signal: AbortSignal.timeout(30_000),
          });
          if (!res.ok) {
            drop();
            continue;
          }
          const { import: now, wait } = await res.json();
          if (now.state !== "running" || wait) drop();
        } catch {
          drop();
        }
      }
    };
    await Promise.all(Array.from({ length: HANDS }, hand));
  },
};
