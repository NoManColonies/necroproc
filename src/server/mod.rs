//! Axum server: router, REST handlers, SSE streams. The read surface
//! (`GET /processes`, output dump, both SSE streams, broadcast hub,
//! snapshot-before-subscribe) lands in phase 8; the write endpoints
//! (`POST /pin`, unpin, start/stop/restart) in phase 10 with the logic
//! they serve.
