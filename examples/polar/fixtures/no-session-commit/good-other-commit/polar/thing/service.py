class Offsets:
    def commit(self): ...


def ack(offsets: Offsets):
    offsets.commit()
