//! A function of the app in a test: the test holds each call and answers it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use super::driver::LocalFuture;
use super::request::Cancel;

type Answer<R> = Rc<RefCell<(Option<R>, Option<Waker>)>>;

pub struct Call<I, R> {
    pub input: I,
    pub cancel: Cancel,
    answer: Answer<R>,
}

impl<I, R> Call<I, R> {
    /// Gives the answer. The clock delivers it at its next step.
    pub fn answer(self, result: R) {
        let waker = {
            let mut answer = self.answer.borrow_mut();
            answer.0 = Some(result);
            answer.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

pub struct Calls<I, R>(Rc<RefCell<VecDeque<Call<I, R>>>>);

impl<I, R> Clone for Calls<I, R> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<I: 'static, R: 'static> Calls<I, R> {
    pub fn new() -> Self {
        Self(Rc::default())
    }

    /// The function to give to a load or to a write.
    pub fn function(&self) -> impl Fn(I, Cancel) -> LocalFuture<R> + 'static {
        let calls = Rc::clone(&self.0);
        move |input, cancel| {
            let answer = Answer::<R>::default();
            let waits = Rc::clone(&answer);
            calls.borrow_mut().push_back(Call {
                input,
                cancel,
                answer,
            });
            Box::pin(poll_fn(move |cx| {
                let mut waits = waits.borrow_mut();
                match waits.0.take() {
                    Some(result) => Poll::Ready(result),
                    None => {
                        waits.1 = Some(cx.waker().clone());
                        Poll::Pending
                    }
                }
            }))
        }
    }

    /// The oldest call that the test did not take yet.
    pub fn next(&self) -> Option<Call<I, R>> {
        self.0.borrow_mut().pop_front()
    }
}
