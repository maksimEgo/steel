"""Compare response times on the loopback Axum example."""
import http.client
import statistics
import time

results = {"stream": [], "buffer": []}
expected = (
    b"<!doctype html><html><head><title>News</title></head><body>"
    b"<p>Steel &amp; Rust</p></body></html>"
)
for i in range(10):
    for mode in list(results)[::1 if i % 2 else -1]:
        conn = http.client.HTTPConnection("127.0.0.1", 8177, timeout=2)
        try:
            start = time.perf_counter()
            conn.request("GET", "/" + mode)
            response = conn.getresponse()
            head = response.read(1)
            first = time.perf_counter()
            html = head + response.read()
            end = time.perf_counter()
            if response.status != 200 or html != expected:
                raise ValueError(f"unexpected response for {mode}")
            results[mode].append(((first - start) * 1000, (end - start) * 1000))
        finally:
            conn.close()

print("mode first_body_byte_ms complete_ms")
for mode, times in results.items():
    print(mode, *[round(statistics.median(t), 3) for t in zip(*times)])
