import asyncio
import time


def retry():
    time.sleep(1)


def fetch():
    retry()


async def page():
    await asyncio.to_thread(fetch)
