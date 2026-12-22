class Runner:
    def execute(self, name: str) -> None:
        self.last = name


def nightly(runner: Runner, day: str) -> None:
    runner.execute(f"report-{day}")
