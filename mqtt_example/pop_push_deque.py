from collections import deque


class PopPushDeque:
    def __init__(self, length) -> None:
        self._queue = deque([0 for _ in range(length)])

    def data(self):
        return list(self._queue)  # type: ignore

    def insert(self, point):
        self._queue.popleft()
        self._queue.append(point)