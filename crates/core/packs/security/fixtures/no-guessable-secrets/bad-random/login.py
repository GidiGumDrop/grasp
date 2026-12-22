import random


def new_token():
    return "".join(random.choices("abcdef0123456789", k=32))
